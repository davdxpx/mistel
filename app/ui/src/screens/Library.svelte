<script lang="ts" module>
  import type { Tab } from '$lib/library/model';

  /** What the screen showed last, so that coming back finds it as it was. */
  const kept = $state({ tab: 'all' as Tab, words: '', sel: null as string | null });
</script>

<script lang="ts">
  import { onMount } from 'svelte';
  import Button from '../components/Button.svelte';
  import Field from '../components/Field.svelte';
  import FitGrid from '../components/FitGrid.svelte';
  import PageHeader from '../components/PageHeader.svelte';
  import Row from '../components/Row.svelte';
  import Segment from '../components/Segment.svelte';
  import State from '../components/State.svelte';
  import TableHead from '../components/TableHead.svelte';
  import { commands } from '$lib/commands.svelte';
  import { handoff } from '$lib/handoff.svelte';
  import { baseName, filterRows, finding, fileName, grid, keepSelection, placeState, rows, sameNames, tabCounts, type RowState } from '$lib/library/model';
  import { library } from '$lib/library/store.svelte';
  import { openSettings } from '$lib/settings/store.svelte';
  import type { Copied } from '$lib/library/types';
  import type { Fit } from '../components/FitCell.svelte';
  import { toasts } from '$lib/toasts.svelte';
  import { workspace } from '$lib/workspace.svelte';

  /** Every game in the library folders, the fit of its cheats per game version, and where they run. */

  const COLS = '30px 1.6fr .9fr .8fr 1.1fr 1.3fr';
  const CELL: Record<RowState, Fit> = { port: 'warn', new: 'ok', off: 'bad', none: 'off', ok: 'ok' };

  const all = $derived(library.index ? rows(library.index, library.keys) : []);
  const counts = $derived(tabCounts(all));
  const shown = $derived(filterRows(all, kept.tab, kept.words));
  const cur = $derived(shown.find((r) => r.gameId === keepSelection(shown, kept.sel)) ?? null);
  const cells = $derived(cur && library.index ? grid(library.index, cur) : []);
  const scan = $derived(library.progress.scan);
  const empty = $derived(!library.config.folders.length);

  let where = $state<{ name: string; path: string; text: string; cls: string }[]>([]);
  $effect(() => {
    const r = cur;
    const targets = library.config.targets;
    if (!r) return void (where = []);
    let live = true;
    library
      .states(targets.map((t) => ({ from: r.file.path, inPack: r.file.in_pack, to: t.path })))
      .then((st) => {
        if (!live) return;
        where = targets.map((t, i) => {
          const p = placeState([st[i]]);
          const off = r.state === 'port' && st[i] === 'same';
          return { ...t, text: off ? `Stays off on ${r.version}` : p.text, cls: off ? 'warn' : p.cls };
        });
      })
      .catch(() => (where = []));
    return () => (live = false);
  });

  const sub = $derived.by(() => {
    if (scan) return scan.total ? `Scanning ${scan.done} of ${scan.total} files` : 'Looking through the folders';
    if (!library.index) return 'Your games and the cheats for each game version';
    const n = all.length;
    return `${n} game${n === 1 ? '' : 's'}, ${counts.new} with a new version of their cheats`;
  });

  async function addFiles() {
    const into = library.config.folders[0];
    if (!into) {
      openSettings('folders');
      toasts.show('Add a folder for your cheat files first', 'info');
      return;
    }
    const { open, message } = await import('@tauri-apps/plugin-dialog');
    const picked = await open({ multiple: true, title: 'Add cheat files', filters: [{ name: 'Cheat files and packs', extensions: ['mncf', 'mncp'] }] });
    if (!picked?.length) return;
    const twice = sameNames(picked);
    if (twice.length) {
      toasts.show(`More than one picked file is named ${twice.join(', ')}; add them one at a time`, 'warn');
      return;
    }
    // a file of the same name in the folder is the player's: it stays unless they say to replace it
    const items = picked.map((from) => ({ from, to: into, keepOther: true }));
    const added = (r: Copied) => `Added ${r.written} file${r.written === 1 ? '' : 's'}`;
    const r = await library.copy(items, added);
    if (r?.others.length) {
      const names = r.others.map(baseName);
      const one = names.length === 1;
      const answer = await message(
        `${into} has ${one ? 'another file' : 'other files'} named ${names.join(', ')}. Replace ${one ? 'it' : 'them'} with the ${one ? 'file' : 'files'} you picked?`,
        { title: 'Add cheat files', kind: 'warning', buttons: { ok: 'Replace', cancel: 'Keep yours' } },
      );
      if (answer === 'Replace' || answer === 'Ok') {
        const again = items.filter((it) => names.includes(baseName(it.from))).map((it) => ({ ...it, keepOther: false }));
        await library.copy(again, (x) => `Replaced ${x.written} file${x.written === 1 ? '' : 's'}`);
      }
    }
    if (r) await library.scan();
  }

  async function addFolder() {
    const { open } = await import('@tauri-apps/plugin-dialog');
    const picked = await open({ directory: true, multiple: false, title: 'Cheat files' });
    if (typeof picked === 'string') await library.setConfig({ ...$state.snapshot(library.config), folders: [...library.config.folders, picked] });
  }

  function port() {
    if (!cur) return;
    handoff.port = { gameId: cur.gameId, file: cur.file.path, inPack: cur.file.in_pack, to: cur.version };
    workspace.go('port');
  }

  function edit() {
    if (!cur) return;
    const f = cur.file;
    if (f.in_pack) workspace.open('pack', f.path, fileName({ ...f, in_pack: null }), { path: f.path });
    else workspace.open('mncf', f.path, fileName(f), { path: f.path });
  }

  function choose() {
    if (!cur) return;
    handoff.test = { file: cur.file.path, inPack: cur.file.in_pack };
    workspace.go('test');
  }

  onMount(() => {
    library.start();
    return commands.add(
      { id: 'library.add', label: 'Add cheat files', keys: 'Ctrl O', when: () => workspace.screen === 'library' && !workspace.active, run: addFiles },
      { id: 'library.scan', label: 'Scan the library again', when: () => !library.progress.scan, run: () => library.scan() },
      { id: 'library.folders', label: 'Library folders', run: () => openSettings('folders') },
    );
  });
</script>

<PageHeader title="Library" {sub}>
  {#if scan}<Button onclick={() => library.cancel('scan')}>Stop</Button>{/if}
  <Field placeholder="Filter by game or cheat" aria-label="Filter by game or cheat" style="width:280px" bind:value={kept.words} />
  <Button onclick={() => openSettings('folders')}>Folders</Button>
  <Button variant="pri" keys="Ctrl O" onclick={addFiles}>Add cheat files</Button>
</PageHeader>
{#if empty}
  <div class="first">
    <span class="h3">Where are your cheat files?</span>
    <span class="note">Settings keeps the folders the Library scans, the dumps of your games and the places the cheats run.</span>
    <Button onclick={addFolder}>Add a cheat folder</Button>
    <Button onclick={() => openSettings('folders')}>All folders in Settings</Button>
  </div>
{/if}
<div class="bar">
  <Segment label="Which games" bind:value={kept.tab} options={[
    { value: 'all', label: 'All', count: counts.all },
    { value: 'new', label: 'New version', count: counts.new },
    { value: 'port', label: 'Needs a port', count: counts.port },
    { value: 'mine', label: 'Made by you', count: counts.mine },
  ]} />
  {#if library.index?.problems.length}
    <span class="meta" title={library.index.problems.map(([p, w]) => `${p}: ${w}`).join('\n')}>{library.index.problems.length} could not be read</span>
  {/if}
  <span class="meta push">Sorted by name</span>
</div>
<div class="body">
  <section class="list">
    <TableHead columns={COLS} labels={['', 'Game', 'Your version', 'Cheats on', 'Signed by', 'State']} />
    {#each shown as r (r.gameId)}
      <Row columns={COLS} height={52} selected={r.gameId === cur?.gameId} onclick={() => (kept.sel = r.gameId)}>
        <span class="cover" style="background:{r.cover.bg};color:{r.cover.fg}">{r.initials}</span>
        <span class="two"><span class="name">{r.name}</span><span class="meta mono">{fileName(r.file)}</span></span>
        <span class="mono ver">{r.version}</span>
        <span>{r.fitting} of {r.total}</span>
        <span class="signer">{r.signer}</span>
        <State fit={CELL[r.state]}>{r.stateText}</State>
      </Row>
    {:else}
      <p class="none note">
        {#if library.error}{library.error}
        {:else if empty}Add the folders with your cheat files above, and Mistel lists every game in them.
        {:else if scan}Reading your folders.
        {:else if all.length}No game matches.
        {:else}No cheat files in these folders yet.{/if}
      </p>
    {/each}
  </section>
  <aside class="insp">
    {#if cur}
      <div class="band" style="background:{cur.cover.bg};color:{cur.cover.fg}">
        <span class="big">{cur.initials}</span>
        <span class="two"><span class="title">{cur.name}</span><span class="mono tid">{cur.gameId}</span></span>
      </div>
      <div class="sect">
        <div class="head"><span class="h3">Cheats across game versions</span><span class="meta push">{cur.total} cheats, one square each</span></div>
        {#each cells as g (g.label)}
          <div class="ver-row"><span class="mono ver" title={g.checked ? 'Checked against a dump' : 'Not checked against a dump'}>{g.label}</span><FitGrid cells={g.cells} label="{g.label}: {g.cells.length} cheats" /></div>
        {/each}
        <div class="legend"><State fit="ok">Fits</State><State fit="warn">Needs a port</State><State fit="bad">Stays off</State><State fit="off">Not in this version</State></div>
        <div class="note">{finding(cur)}</div>
      </div>
      <div class="sect">
        <span class="h3">Where these cheats run</span>
        {#each where as w (w.path)}
          <div class="place"><span class="two"><span class="wname">{w.name}</span><span class="meta mono" title={w.path}>{w.path}</span></span><span class="st {w.cls}">{w.text}</span></div>
        {:else}
          <span class="note">No places yet. Add a device's cheats folder or an SD card in Settings, Runtimes and export.</span>
        {/each}
      </div>
      <div class="sect acts">
        <Button variant="pri" onclick={port}>{cur.state === 'port' ? `Port to ${cur.version}` : 'Port'}</Button>
        <Button onclick={edit}>Open in the editor</Button>
        <Button onclick={choose}>Choose cheats</Button>
      </div>
    {/if}
  </aside>
</div>

<style>
  .bar { display: flex; align-items: center; gap: 12px; padding: 12px 24px; border-bottom: 1px solid var(--rule); }
  .body { flex: 1; min-height: 0; display: grid; grid-template-columns: minmax(0, 1fr) 404px; }
  .list { overflow: auto; }
  .cover { width: 30px; height: 30px; border-radius: 4px; display: grid; place-items: center; font-size: 13px; font-weight: 700; }
  .two { display: flex; flex-direction: column; min-width: 0; }
  .name { font-weight: 600; }
  .ver { font-size: 13px; }
  .signer { color: var(--ink2); }
  .none { padding: 24px; margin: 0; }
  .band { display: flex; align-items: center; gap: 16px; padding: 20px; min-height: 112px; transition: background-color var(--t-mid) var(--ease); }
  .big { font-size: 44px; font-weight: 700; letter-spacing: -0.03em; line-height: 1; }
  .title { font-size: 20px; font-weight: 700; letter-spacing: -0.01em; }
  .tid { font-size: 13px; }
  .head { display: flex; align-items: baseline; }
  .ver-row { display: grid; grid-template-columns: 52px 1fr; gap: 10px; align-items: center; }
  .legend { display: flex; flex-wrap: wrap; gap: 14px; color: var(--ink2); }
  .place { display: flex; align-items: center; gap: 10px; }
  .place .two { flex: 1; }
  .wname { font-weight: 500; }
  .two .mono.meta { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .acts { border-bottom: 0; flex-direction: row; flex-wrap: wrap; gap: 8px; }
  .first { display: flex; align-items: center; gap: 12px; flex-wrap: wrap; padding: 16px 24px; border-bottom: 1px solid var(--rule); background: var(--wash); }
  .first .note { flex: 1; min-width: 240px; }
</style>
