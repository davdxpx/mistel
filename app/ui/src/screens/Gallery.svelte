<script lang="ts">
  import Button from '../components/Button.svelte';
  import Checkbox from '../components/Checkbox.svelte';
  import Field from '../components/Field.svelte';
  import FitCell, { FIT_WORDS, type Fit } from '../components/FitCell.svelte';
  import FitGrid from '../components/FitGrid.svelte';
  import InspectorSection from '../components/InspectorSection.svelte';
  import Kbd from '../components/Kbd.svelte';
  import PageHeader from '../components/PageHeader.svelte';
  import Row from '../components/Row.svelte';
  import Segment from '../components/Segment.svelte';
  import Select from '../components/Select.svelte';
  import State from '../components/State.svelte';
  import Switch from '../components/Switch.svelte';
  import TableHead from '../components/TableHead.svelte';
  import Tag from '../components/Tag.svelte';
  import { commands, palette } from '$lib/commands.svelte';
  import { toasts } from '$lib/toasts.svelte';
  import { workspace } from '$lib/workspace.svelte';

  /** Development only: every component in all its states, with made-up data. */
  let seg = $state<'all' | 'pattern' | 'code'>('all');
  let run = $state<'always' | 'held' | 'once' | 'toggle'>('always');
  let name = $state('Infinite health');
  let group = $state<'player' | 'items' | 'world'>('player');
  let ask = $state(true);
  let off = $state(false);
  let sw1 = $state(true);
  let sw2 = $state(false);
  let picked = $state(1);
  let open = $state(true);

  let seed = 5;
  const rnd = () => (seed = (seed * 16807) % 2147483647) / 2147483647;
  const pick = (): Fit => { const r = rnd(); return r < 0.62 ? 'ok' : r < 0.85 ? 'warn' : r < 0.93 ? 'bad' : 'off'; };
  let cells = $state(Array.from({ length: 60 }, pick));
  let one = $state<Fit>('ok');
  const FITS: Fit[] = ['ok', 'warn', 'bad', 'off'];

  const COLS = '30px 1.6fr .9fr .8fr 1.3fr';
  const rows = [
    { ini: 'LD', name: 'Lumen Drift', file: 'lumen-drift.mncf', ver: '1.0.2', on: '12 of 60', fit: 'ok' as Fit, state: 'All fit' },
    { ini: 'HR', name: 'Harbor Rush', file: 'harbor-rush.mncf', ver: '2.1.0', on: '4 of 18', fit: 'warn' as Fit, state: '3 need a port' },
    { ini: 'QS', name: 'Quiet Sprout', file: 'quiet-sprout.mncf', ver: '1.4.0', on: '0 of 9', fit: 'bad' as Fit, state: '2 stay off' },
  ];

  const sampleCmd = $derived(commands.list.find((c) => c.id === 'dev.samples'));
  const active = $derived(workspace.activeTab);
</script>

<PageHeader title="Components" sub="Every component of the design system in all its states">
  <Button onclick={() => (palette.open = true)} keys="Ctrl K">Command palette</Button>
</PageHeader>

<div class="gal">
  <section>
    <h2 class="h2">Buttons</h2>
    <div class="line">
      <Button variant="pri" keys="Ctrl Enter">Sign and release</Button>
      <Button>Save to a folder</Button>
      <Button variant="bad">Revoke</Button>
      <Button icon="port">Port</Button>
      <Button disabled>Not now</Button>
      <Button variant="pri" disabled keys="Ctrl S">Save</Button>
    </div>
    <div class="line"><Kbd keys="Ctrl K" /><Kbd keys="Ctrl Shift T" /><Kbd keys="Esc" /></div>
  </section>

  <section>
    <h2 class="h2">Segments</h2>
    <Segment label="Filter" bind:value={seg} options={[{ value: 'all', label: 'All', count: 60 }, { value: 'pattern', label: 'Pattern', count: 18 }, { value: 'code', label: 'Code changed', count: 4 }]} />
    <Segment label="How it runs" bind:value={run} options={[{ value: 'always', label: 'Always' }, { value: 'held', label: 'While held' }, { value: 'once', label: 'Once' }, { value: 'toggle', label: 'On and off' }]} />
    <span class="meta">Arrow keys move the choice.</span>
  </section>

  <section>
    <h2 class="h2">Fields</h2>
    <div class="two">
      <Field label="Name" bind:value={name} />
      <Select label="Group" bind:value={group} options={[{ value: 'player', label: 'Player' }, { value: 'items', label: 'Items' }, { value: 'world', label: 'World' }]} />
      <Field label="Works while held" mono value="ZL" />
      <Field label="Switches on and off with" mono placeholder="for example L+DUP" />
      <Field label="Not editable" value="0100A1B2C3D40000" mono disabled />
      <Select label="Not editable" value="x" options={[{ value: 'x', label: 'Signed by Mine' }]} disabled />
    </div>
  </section>

  <section>
    <h2 class="h2">Choices</h2>
    <div class="line">
      <Checkbox bind:checked={ask}>Ask first</Checkbox>
      <Checkbox bind:checked={off}>Keep cheats off on start</Checkbox>
      <Checkbox checked disabled>Locked on</Checkbox>
    </div>
    <div class="line">
      <Switch bind:on={sw1} label="Infinite health" /><Switch bind:on={sw2} label="Moon jump" /><Switch on disabled label="Locked" />
      <span class="meta">{sw1 ? 'On' : 'Off'}, {sw2 ? 'on' : 'off'}</span>
    </div>
    <div class="line"><Tag>needs master</Tag><Tag>radio speed</Tag><Tag mono>+ tag</Tag></div>
  </section>

  <section>
    <h2 class="h2">States and the fit grid</h2>
    <div class="col">
      <State fit="ok">Fits, expect matches</State>
      <State fit="warn">Needs a port, offsets only for another version</State>
      <State fit="bad">Stays off: expect-mismatch, build-unknown</State>
      <State fit="off">Not in this version, or left out</State>
    </div>
    <FitGrid {cells} label="60 cheats of lumen-drift.mncf" />
    <div class="line">
      <Button onclick={() => (cells = cells.map(pick))}>Shuffle the grid</Button>
      {#each FITS as f (f)}<button type="button" class="pick" class:on={one === f} onclick={() => (one = f)}><FitCell fit={f} size={9} />{FIT_WORDS[f]}</button>{/each}
      <FitCell fit={one} size={24} />
    </div>
  </section>

  <section class="wide">
    <h2 class="h2">Table head and rows</h2>
    <div class="table">
      <TableHead columns={COLS} labels={['', 'Game', 'Your version', 'Cheats on', 'State']} />
      {#each rows as r, i (r.file)}
        <Row columns={COLS} height={52} selected={picked === i} onclick={() => (picked = i)}>
          <span class="cover">{r.ini}</span>
          <span class="stack"><span class="strong">{r.name}</span><span class="meta mono">{r.file}</span></span>
          <span class="mono small">{r.ver}</span>
          <span>{r.on}</span>
          <State fit={r.fit}>{r.state}</State>
        </Row>
      {/each}
    </div>
  </section>

  <section>
    <h2 class="h2">Inspector sections</h2>
    <div class="insp-demo">
      <InspectorSection title="Cheats across game versions" meta="60 cheats, one square each">
        <FitGrid {cells} columns={20} />
      </InspectorSection>
      <InspectorSection title="File" collapsible bind:open>
        <dl class="kv"><dt>Title ID</dt><dd class="mono">0100A1B2C3D40000</dd><dt>Signed by</dt><dd>Mine 2027</dd><dt>Version</dt><dd>v4</dd></dl>
      </InspectorSection>
      <InspectorSection title="Code" collapsible open={false}>
        <pre class="code">main+0x1C3B10  fmov s0, #2.0
main+0x1C3B14  str  s0, [x19, #0x48]</pre>
      </InspectorSection>
    </div>
  </section>

  <section>
    <h2 class="h2">Toasts</h2>
    <div class="line">
      <Button onclick={() => toasts.show('Saved lumen-drift.mncf')}>Note</Button>
      <Button onclick={() => toasts.show('Ported 58 of 60 cheats to 1.1.0', 'ok')}>Done</Button>
      <Button onclick={() => toasts.show('2 cheats need a port', 'warn')}>Needs a look</Button>
      <Button onclick={() => toasts.show('The signature does not match', 'bad')}>Problem</Button>
      <Button onclick={() => toasts.show('Closed lumen-drift.mncf', 'info', { label: 'Undo', run: () => workspace.reopen() })}>With an action</Button>
    </div>
  </section>

  <section>
    <h2 class="h2">Tabs</h2>
    <div class="line">
      <Button variant="pri" onclick={() => sampleCmd?.run()}>Open sample tabs</Button>
      <Button disabled={!active} onclick={() => active && workspace.setDirty(active.id, !active.dirty)}>Toggle unsaved on the front tab</Button>
    </div>
    <span class="note">Drag a tab to move it, middle click or Ctrl W closes it, Ctrl Shift T brings it back, Ctrl Tab goes to the next one. Open tabs come back on the next start.</span>
  </section>
</div>

<style>
  .gal { padding: 24px; display: grid; grid-template-columns: repeat(2, minmax(0, 1fr)); gap: 36px 48px; align-content: start; }
  section { display: flex; flex-direction: column; gap: 12px; }
  .wide { grid-column: span 2; }
  .line { display: flex; gap: 8px 16px; flex-wrap: wrap; align-items: center; }
  .col { display: flex; flex-direction: column; gap: 8px; }
  .two { display: grid; grid-template-columns: repeat(2, minmax(0, 1fr)); gap: 14px 16px; }
  .table { border: 1px solid var(--rule); border-radius: var(--radius); overflow: hidden; }
  .table :global(.row:last-child) { border-bottom: 0; }
  .cover { width: 30px; height: 30px; display: grid; place-items: center; background: var(--leaf); border-radius: 4px; font-weight: 700; font-size: 13px; }
  .stack { display: flex; flex-direction: column; }
  .strong { font-weight: 600; }
  .small { font-size: 13px; }
  .insp-demo { border: 1px solid var(--rule); border-radius: var(--radius); }
  .insp-demo :global(.sect:last-child) { border-bottom: 0; }
  .pick { display: inline-flex; align-items: center; gap: 6px; border: 1px solid transparent; background: none; padding: 2px 6px; border-radius: 4px; cursor: pointer; font-size: 13px; }
  .pick.on { border-color: var(--rule2); background: var(--wash); }
</style>
