<script lang="ts">
  import { slide } from 'svelte/transition';
  import Checkbox from '../components/Checkbox.svelte';
  import Segment from '../components/Segment.svelte';
  import Select from '../components/Select.svelte';
  import Switch from '../components/Switch.svelte';
  import TableHead from '../components/TableHead.svelte';
  import Tag from '../components/Tag.svelte';
  import { MID, ease, ms } from '$lib/motion';
  import type { CheatView, Val, ValueView } from './api';
  import type { Doc } from './doc.svelte';
  import { reasonWords } from './reasons';
  import TextField from './TextField.svelte';

  /** The cheat in front as a form. Every change goes through the format library and comes back as the file's text. */
  let { doc, cheat }: { doc: Doc; cheat: CheatView } = $props();

  const RUNS = [
    { value: 'on', label: 'On', help: 'Patches stay applied while it is on; switching it off puts the game code back.' },
    { value: 'once', label: 'Once', help: 'Writes once, then switches itself off and shows as done.' },
    { value: 'action', label: 'On a press', help: 'Writes each time its buttons are pressed.' },
    { value: 'timed', label: 'For a time', help: 'Works for a set number of seconds, then switches itself off.' },
    { value: 'monitor', label: 'Only shows', help: 'Only reads a value and shows it.' },
  ];
  const NUMBER = /^-?(0x[0-9a-f]+|\d+(\.\d+)?([eE]-?\d+)?)$/i;
  const LIMITS: Record<string, string> = {
    movz: 'movz holds whole numbers from 0 to 65535.',
    'movz-movk': 'movz and movk hold whole numbers from 0 to 4294967295.',
  };

  function set(key: string[], value: Val | null): void {
    void doc.edit({ op: 'set', cheat: cheat.index, key, value });
  }
  const str = (v: string): Val | null => (v.trim() ? { t: 'str', v } : null);
  const num = (v: string): Val => ({ t: 'num', v });
  const notNumber = (v: string) => (v.trim() === '' || NUMBER.test(v.trim()) ? null : `${v} is not a number`);

  const groups = $derived.by(() => {
    const names = new Set((doc.model?.cheats ?? []).map((c) => c.group).filter((g): g is string => !!g));
    return [{ value: '', label: 'No group' }, ...[...names].map((g) => ({ value: g, label: g }))];
  });
  const help = $derived(RUNS.find((r) => r.value === cheat.run)?.help ?? '');
  const places = $derived(doc.checkedCheat === cheat.index ? (doc.check?.places ?? []) : []);
  const manyOps = $derived(new Set(places.map((p) => p.op)).size > 1);
  const names = $derived(new Map((doc.model?.cheats ?? []).map((c) => [c.id, c.name])));

  let adding = $state(false);
  let newTag = $state('');
  function addTag(): void {
    const t = newTag.trim();
    adding = false;
    newTag = '';
    if (t && !cheat.tags.includes(t)) set(['tags'], { t: 'strs', v: [...cheat.tags, t] });
  }
  function removeTag(t: string): void {
    const rest = cheat.tags.filter((x) => x !== t);
    set(['tags'], rest.length ? { t: 'strs', v: rest } : null);
  }

  const same = (a: string, b: string) => Number(a) === Number(b);
  function bits(v: ValueView): bigint {
    try {
      return BigInt(v.default);
    } catch {
      return 0n;
    }
  }
  function flip(v: ValueView, bit: string): void {
    set(['values', v.id, 'default'], num(String(bits(v) ^ (1n << BigInt(bit)))));
  }
  function valueHead(v: ValueView): string {
    return [`$${v.id}`, v.typ, ...(v.written.length ? [`written by ${v.written.join(', ')}`] : [])].join(', ');
  }
  function focusOnMount(el: HTMLElement) {
    el.focus();
  }
</script>

{#if doc.error}
  <div class="banner" transition:slide={{ duration: ms(MID), easing: ease }}>
    <span class="bad">The source does not read: {doc.error.message}</span>
    <span class="note">The form shows the file as it last read. Fix the source to change it here again.</span>
  </div>
{/if}
{#if cheat.problem}
  <div class="banner" transition:slide={{ duration: ms(MID), easing: ease }}>
    <span class="bad mono">{cheat.problem}</span>
    <span class="note">{reasonWords(cheat.problem)}. A runtime leaves this cheat off in every version.</span>
  </div>
{/if}

<fieldset disabled={!!doc.error}>
  <div class="grid">
    <TextField label="Name" value={cheat.name} onedit={(v) => set(['name'], { t: 'str', v })} />
    <Select label="Group" options={groups} bind:value={() => cheat.group ?? '', (g) => set(['group'], str(g))} />
    <div class="span"><TextField label="What the player reads" value={cheat.about} onedit={(v) => set(['about'], str(v))} /></div>
    <div class="f span">
      How it runs
      <Segment label="How it runs" options={RUNS} bind:value={() => cheat.run, (r) => set(['run'], r === 'on' ? null : { t: 'str', v: r })} />
      <span class="meta" style="font-weight:400">{help}</span>
    </div>
    <TextField label="Works while held" mono value={cheat.hold} placeholder="for example ZL" onedit={(v) => set(['hold'], str(v))} />
    <TextField label="Switches on and off with" mono value={cheat.toggle} placeholder="for example L+DUP" onedit={(v) => set(['toggle'], str(v))} />
    {#if cheat.run === 'action' || cheat.press}
      <TextField label="Pressed with" mono value={cheat.press} placeholder="for example L" onedit={(v) => set(['press'], str(v))} />
    {/if}
    {#if cheat.run === 'timed' || cheat.duration}
      <TextField label="For how many seconds" mono value={cheat.duration} invalid={notNumber} onedit={(v) => set(['duration'], v.trim() ? num(v) : null)} />
    {/if}
    <div class="f span">
      Tags and relations
      <div class="tags">
        {#if cheat.master}<Tag>master</Tag>{/if}
        {#each cheat.requires as r (r)}<Tag>needs {names.get(r) ?? r}</Tag>{/each}
        {#each cheat.excludes as r (r)}<Tag>not with {names.get(r) ?? r}</Tag>{/each}
        {#if cheat.radio}<Tag>radio {cheat.radio}</Tag>{/if}
        {#each cheat.tags as t (t)}
          <span class="tag rm">{t}<button type="button" aria-label="Remove tag {t}" onclick={() => removeTag(t)}>&times;</button></span>
        {/each}
        {#if adding}
          <input class="fld mono newtag" aria-label="New tag" bind:value={newTag} use:focusOnMount
            onkeydown={(e) => { if (e.key === 'Enter') addTag(); if (e.key === 'Escape') { adding = false; newTag = ''; } }} onblur={addTag} />
        {:else}
          <button type="button" class="tag mono plus" onclick={() => (adding = true)}>+ tag</button>
        {/if}
      </div>
    </div>
  </div>

  {#each cheat.values as v (v.id)}
    <div class="box">
      <div class="boxhead"><span class="h3">Value the player sets</span><span class="meta push mono">{valueHead(v)}</span></div>
      <div class="boxbody">
        {#if v.encode === 'fmov'}
          <div class="steps">
            {#each v.steps as s (s)}
              <button type="button" class="step mono" class:on={same(s, v.default)} aria-pressed={same(s, v.default)} onclick={() => set(['values', v.id, 'default'], num(s))}>{s}</button>
            {/each}
          </div>
          <span class="note">fmov holds only some numbers, so these are the steps the player picks from. {(Math.floor(Math.abs(Number(v.default))) + 0.1).toFixed(1)} would turn the cheat off with value-out-of-range.</span>
        {:else if v.choices}
          <div class="narrow">
            <Select label="Default" options={v.choices.map((c) => ({ value: c.value, label: c.name }))}
              bind:value={() => v.choices?.find((c) => same(c.value, v.default))?.value ?? '', (c) => set(['values', v.id, 'default'], num(c))} />
          </div>
        {:else if v.typ === 'bool'}
          <label class="sw"><Switch label="On at first" bind:on={() => v.default === 'true', (b) => set(['values', v.id, 'default'], { t: 'bool', v: b })} />On at first</label>
        {:else if v.flags}
          <div class="flags">
            {#each v.flags as fl (fl.value)}
              <Checkbox bind:checked={() => (bits(v) & (1n << BigInt(fl.value))) !== 0n, () => flip(v, fl.value)}>{fl.name}</Checkbox>
            {/each}
          </div>
        {:else}
          <div class="narrow">
            <TextField label="Default" mono value={v.default} invalid={notNumber} onedit={(x) => x.trim() && set(['values', v.id, 'default'], num(x))} />
          </div>
          <span class="note">
            {#if v.encode && LIMITS[v.encode]}{LIMITS[v.encode]}{/if}
            {#if v.min !== null || v.max !== null}The player picks from {v.min ?? 'any'} to {v.max ?? 'any'}{#if v.step}, in steps of {v.step}{/if}{#if v.unit}&nbsp;{v.unit}{/if}.{/if}
          </span>
        {/if}
      </div>
    </div>
  {/each}

  {#if places.length}
    <div class="places">
      <TableHead columns="56px 1.5fr 1fr 1fr" labels={['Build', 'Where', 'Expect', 'Writes']} />
      {#each places as p, i (i)}
        <div class="prow" style="grid-template-columns:56px 1.5fr 1fr 1fr">
          <span class="mono">{p.build}</span>
          <span class="mono">{#if manyOps}<span class="meta">{p.kind} </span>{/if}{p.at}</span>
          <span class="mono">{p.expect}</span>
          <span class="mono" class:ok={p.ok} class:warn={!p.ok}>{p.writes}</span>
        </div>
      {/each}
    </div>
  {/if}
</fieldset>

<style>
  fieldset { border: 0; margin: 0; padding: 0; min-width: 0; }
  .banner { margin: 16px 24px 0; padding: 10px 14px; border: 1px solid var(--rule); border-radius: var(--radius); background: var(--badbg); display: flex; flex-direction: column; gap: 2px; font-size: 13px; }
  .grid { padding: 18px 24px; display: grid; grid-template-columns: repeat(2, minmax(0, 1fr)); gap: 14px 16px; }
  .span { grid-column: span 2; }
  .f { display: flex; flex-direction: column; gap: 5px; font-size: 13px; color: var(--ink2); font-weight: 500; }
  .tags { display: flex; gap: 6px; flex-wrap: wrap; align-items: center; font-weight: 400; color: var(--ink); }
  .rm { display: inline-flex; align-items: center; gap: 4px; }
  .rm button { border: 0; background: none; padding: 0 2px; cursor: pointer; color: var(--ink3); font-size: 14px; line-height: 1; }
  .rm button:hover { color: var(--ink); }
  .plus { cursor: pointer; color: var(--ink); }
  .plus:hover { border-color: var(--rule2); }
  .newtag { height: 24px; width: 140px; font-size: 13px; }
  .box { margin: 0 24px 16px; border: 1px solid var(--rule); border-radius: var(--radius); }
  .boxhead { display: flex; align-items: baseline; padding: 12px 14px; border-bottom: 1px solid var(--rule); }
  .boxbody { padding: 14px; display: flex; flex-direction: column; gap: 10px; }
  .steps { display: flex; align-items: center; gap: 6px; flex-wrap: wrap; }
  .step { height: 30px; min-width: 46px; padding: 0 10px; border-radius: var(--radius); cursor: pointer; font-weight: 500; font-size: 13px; border: 1px solid var(--rule2); background: var(--paper); color: var(--ink); transition: background-color var(--t-fast) var(--ease), color var(--t-fast) var(--ease), border-color var(--t-fast) var(--ease), transform var(--t-fast) var(--ease); }
  .step:hover { border-color: var(--ink3); }
  .step:active { transform: scale(0.96); }
  .step.on { background: var(--ink); border-color: var(--ink); color: #ffffff; }
  .narrow { max-width: 260px; }
  .sw { display: inline-flex; align-items: center; gap: 10px; }
  .flags { display: flex; flex-wrap: wrap; gap: 8px 18px; }
  .places { margin: 0 24px 20px; border: 1px solid var(--rule); border-radius: var(--radius); overflow: hidden; }
  .places :global(.thead) { padding: 0 14px; border-bottom: 0; }
  .prow { display: grid; gap: 12px; padding: 9px 14px; border-top: 1px solid var(--rule); font-size: 13px; align-items: center; }
  .prow span { overflow-wrap: anywhere; }
</style>
