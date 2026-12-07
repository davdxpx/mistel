<script lang="ts">
  import { onMount, untrack } from 'svelte';
  import Button from '../components/Button.svelte';
  import Field from '../components/Field.svelte';
  import PageHeader from '../components/PageHeader.svelte';
  import Row from '../components/Row.svelte';
  import Select from '../components/Select.svelte';
  import State from '../components/State.svelte';
  import TableHead from '../components/TableHead.svelte';
  import { addDumpFolder } from '$lib/folders.svelte';
  import { handoff } from '$lib/handoff.svelte';
  import { library } from '$lib/library/store.svelte';
  import type { Version } from '$lib/port/model';
  import { message } from '$lib/port/store.svelte';
  import { inTauri } from '$lib/status.svelte';
  import { toasts } from '$lib/toasts.svelte';
  import { workspace } from '$lib/workspace.svelte';
  import { ports, runOf, setup, startFromSetup, type PortTab } from '../port/tab';

  /** Where a port is set up: the cheat file, the version it has, the version it goes to, and the mains of both. */

  const file = $derived(setup.file);
  const versions = $derived(setup.versions);
  const from = $derived(setup.fromVersion);
  const to = $derived(setup.toVersion);
  const problems = $derived(setup.problems);
  const scanning = $derived(!!library.progress.scan);
  const short = (id: string) => id.slice(0, 8);

  const fileOptions = $derived([
    { value: '', label: setup.files.length ? 'Pick a cheat file' : 'No cheat files in the library yet' },
    ...setup.files.map((f) => ({ value: f.key, label: `${f.gameName ?? f.gameId}: ${f.label}` })),
  ]);

  function line(v: Version): string {
    const main = setup.mainOf(v);
    const where = main ? 'dump found' : 'no dump';
    return v.named ? `${v.label} (${short(v.buildId)}), ${where}` : `Build ${short(v.buildId)}, ${where}`;
  }

  const fromOptions = $derived([
    { value: '', label: 'Pick the version the file has' },
    ...versions.filter((v) => v.inFile).map((v) => ({ value: v.buildId, label: line(v) })),
  ]);
  const toOptions = $derived([
    { value: '', label: 'Pick the version to port to' },
    ...versions.filter((v) => v.buildId !== setup.from).map((v) => ({ value: v.buildId, label: `${line(v)}${v.inFile ? ', in the file' : ''}` })),
  ]);

  const openPorts = $derived(workspace.tabs.filter((t) => t.kind === 'port') as PortTab[]);

  function state(t: PortTab): { text: string; fit: 'ok' | 'warn' | 'bad' | 'off' } {
    if (!ports.has(t.key)) return { text: 'Not run in this session', fit: 'off' };
    const r = runOf(t);
    if (r.phase === 'running' || r.phase === 'stopping') return { text: 'Running', fit: 'warn' };
    if (r.phase === 'failed') return { text: 'Did not run', fit: 'bad' };
    if (r.phase === 'stopped') return { text: 'Stopped', fit: 'off' };
    if (r.phase === 'written' && r.written) return { text: `Written, ${r.written.fit} of ${r.written.total} fit`, fit: 'ok' };
    if (r.view) return { text: `${r.view.fit} of ${r.view.total} would fit, not written`, fit: 'warn' };
    return { text: 'Waiting', fit: 'off' };
  }

  async function dialog() {
    if (!inTauri) {
      toasts.show('Picking files needs the Mistel window', 'warn');
      return null;
    }
    return import('@tauri-apps/plugin-dialog');
  }

  async function pickFile(): Promise<void> {
    const d = await dialog();
    const p = await d?.open({ title: 'Pick a cheat file to port', filters: [{ name: 'Cheat files', extensions: ['mncf'] }] });
    if (typeof p !== 'string') return;
    try {
      await setup.addFile(p);
    } catch (e) {
      toasts.show(message(e), 'bad');
    }
  }

  async function pickMain(side: 'from' | 'to'): Promise<void> {
    const v = side === 'from' ? from : to;
    const d = await dialog();
    const p = await d?.open({ title: v ? `Pick the main module of ${v.label}` : 'Pick a main module' });
    if (typeof p !== 'string') return;
    try {
      await setup.addMain(side, p);
    } catch (e) {
      toasts.show(message(e), 'bad');
    }
  }

  async function addDumps(): Promise<void> {
    const d = await dialog();
    const dir = await d?.open({ directory: true, title: 'Pick a dump folder' });
    if (typeof dir !== 'string') return;
    await addDumpFolder(dir);
    // the scan knows the new dumps now: the versions pick again, keeping the file, both versions and the name given
    if (!setup.fileKey) return;
    const [to, name] = [setup.to, setup.version];
    setup.choose(setup.fileKey, to, from?.inFile ?? null);
    if (to && setup.to === to && name.trim()) setup.version = name;
  }

  function run(): void {
    if (!startFromSetup()) toasts.show(problems[0] ?? 'The port cannot run yet', 'warn');
  }

  // the Library sends a game's file and the version the player plays
  $effect(() => {
    const h = handoff.port;
    if (!h) return;
    handoff.port = null;
    untrack(() => void fromLibrary(h));
  });

  async function fromLibrary(h: { file: string; inPack: string | null; to: string }): Promise<void> {
    try {
      if (!library.index) await library.start();
      await setup.load(h.file, h.inPack, h.to);
      // a version without a name waits here, so that the player can give it the one players see
      if (!setup.problems.length && (setup.toVersion?.inFile || setup.version.trim())) startFromSetup();
    } catch (e) {
      toasts.show(message(e), 'bad');
    }
  }

  onMount(() => {
    if (!library.index && !library.progress.scan) void library.start();
  });
</script>

<PageHeader title="Port" sub="Move cheats to a new game version">
  <Button onclick={addDumps}>Add a dump folder</Button>
  <Button variant="pri" keys="Ctrl Enter" disabled={problems.length > 0} onclick={run}>Run the port</Button>
</PageHeader>
<div class="body">
  <section class="form">
    <div class="inner">
      <div class="pick">
        <Select label="Cheat file" options={fileOptions} bind:value={() => setup.fileKey ?? '', (k) => setup.choose(k || null)} />
        <Button onclick={pickFile}>Pick a file</Button>
      </div>
      {#if file}<span class="meta mono path">{file.inPack ? `${file.inPack} in ${file.path}` : file.path}</span>{/if}
      {#if scanning}<span class="meta">Looking through the library folders for files and dumps</span>{/if}
      {#if file}
        <div class="sides">
          <div class="side">
            <span class="h3">From</span>
            <Select label="The version the file has" options={fromOptions} bind:value={() => setup.from ?? '', (b) => (setup.from = b || null)} />
            <span class="meta mono path">{setup.mainOf(from)?.path ?? 'No main module yet'}</span>
            <Button onclick={() => pickMain('from')}>Pick its main</Button>
          </div>
          <div class="side">
            <span class="h3">To</span>
            <Select label="The new version" options={toOptions} bind:value={() => setup.to ?? '', (b) => setup.pickTo(b || null)} />
            <span class="meta mono path">{setup.mainOf(to)?.path ?? 'No main module yet'}</span>
            <Button onclick={() => pickMain('to')}>Pick its main</Button>
            {#if to && !to.inFile}
              <Field label="Version name in the file" placeholder="1.1.0" bind:value={setup.version} />
              <span class="meta">The version players see. Without one the new build is named by its build ID.</span>
            {/if}
          </div>
        </div>
      {/if}
      <div class="state">
        {#if setup.note}<State fit="bad">{setup.note}</State>{/if}
        {#each problems as p (p)}<State fit="warn">{p}</State>{:else}
          {#if file && from && to}<State fit="ok">Ready: {file.label} from {from.label} to {setup.toWord}</State>{/if}
        {/each}
      </div>
      <span class="note">
        Mistel reads only the main module of each dump, finds every cheat's place in the new version, and writes nothing
        until you say so. A file in a pack is saved beside the pack, never into it.
      </span>
    </div>
  </section>
  {#if openPorts.length}
    <section class="runs">
      <TableHead columns="1.6fr 1fr" labels={['Ports in tabs', 'State']} />
      {#each openPorts as t (t.id)}
        {@const s = state(t)}
        <Row columns="1.6fr 1fr" onclick={() => workspace.activate(t.id)}>
          <span class="mono cut">{t.title}</span>
          <State fit={s.fit}>{s.text}</State>
        </Row>
      {/each}
    </section>
  {/if}
</div>

<style>
  .body { display: flex; flex-direction: column; min-height: 0; overflow: auto; }
  .form { padding: 18px 24px; border-bottom: 1px solid var(--rule); }
  .inner { display: flex; flex-direction: column; gap: 16px; max-width: 980px; }
  .pick { display: grid; grid-template-columns: minmax(0, 1fr) auto; gap: 8px; align-items: end; }
  .sides { display: grid; grid-template-columns: repeat(2, minmax(0, 1fr)); gap: 24px; }
  .side { display: flex; flex-direction: column; gap: 8px; align-items: flex-start; }
  .side :global(label.f) { width: 100%; }
  .path { overflow-wrap: anywhere; }
  .state { display: flex; flex-direction: column; gap: 6px; align-items: flex-start; }
  .cut { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; font-size: 13px; }
</style>
