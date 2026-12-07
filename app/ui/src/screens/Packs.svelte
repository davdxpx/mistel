<script lang="ts">
  import { onMount } from 'svelte';
  import Button from '../components/Button.svelte';
  import Checkbox from '../components/Checkbox.svelte';
  import PageHeader from '../components/PageHeader.svelte';
  import Row from '../components/Row.svelte';
  import State from '../components/State.svelte';
  import TableHead from '../components/TableHead.svelte';
  import { handoff } from '$lib/handoff.svelte';
  import { baseName, packFiles, packRows, placeState, size, staleInPack, vWord, type PackRow } from '$lib/library/model';
  import { library, message } from '$lib/library/store.svelte';
  import type { CopyItem, PackDetails } from '$lib/library/types';
  import { workspace } from '$lib/workspace.svelte';

  /** The packs in the library folders: what each holds, whether it checks out, and copying its cheats where they run. */

  const COLS = '1.6fr 56px .9fr 1.5fr';

  let sel = $state<string | null>(null);
  /** Packs opened from elsewhere for this session. */
  let opened = $state<string[]>([]);
  let details = $state<PackDetails | null>(null);
  let failed = $state<string | null>(null);
  let off = $state<Record<string, boolean>>({});
  let placeStates = $state<Record<string, { text: string; cls: string }>>({});

  const list = $derived(library.index ? packRows(library.index, library.keys) : []);
  const groups = $derived([
    { label: 'Made by you', packs: list.filter((p) => p.mine) },
    { label: 'From others', packs: list.filter((p) => !p.mine) },
  ].filter((g) => g.packs.length));
  const extra = $derived(opened.filter((p) => !list.some((r) => r.pack.path === p)));
  const cur = $derived(sel && (list.some((r) => r.pack.path === sel) || extra.includes(sel)) ? sel : (groups[0]?.packs[0]?.pack.path ?? extra[0] ?? null));
  const row = $derived(list.find((r) => r.pack.path === cur) ?? null);
  const files = $derived(details && library.index ? packFiles(details, library.index, library.keys) : []);
  const mine = $derived(row?.mine ?? false);
  const stale = $derived(details && library.index ? staleInPack(details, library.index) : []);
  const copying = $derived(library.progress.copy);
  const chosen = $derived(library.config.targets.filter((t) => !off[t.path]));

  function items(d: PackDetails, to: string): CopyItem[] {
    return d.files.filter((f) => f.status === 'ok').map((f) => ({ from: d.path, inPack: f.path, to }));
  }

  $effect(() => {
    const path = cur;
    void library.index; // read again after each scan
    if (!path) return void (details = null);
    let live = true;
    library.packDetails(path).then(
      (d) => { if (live) { details = d; failed = null; } },
      (e) => { if (live) { details = null; failed = message(e); } },
    );
    return () => (live = false);
  });

  async function refreshPlaces() {
    const d = details;
    if (!d) return;
    const targets = library.config.targets;
    const st = await Promise.all(targets.map((t) => library.states(items(d, t.path)).catch(() => [])));
    if (d === details) placeStates = Object.fromEntries(targets.map((t, i) => [t.path, placeState(st[i])]));
  }
  $effect(() => {
    void library.config.targets;
    refreshPlaces();
  });

  async function copy() {
    const d = details;
    if (!d) return;
    const all = chosen.flatMap((t) => items(d, t.path));
    await library.copy(all, `Copied the pack to ${chosen.length} place${chosen.length === 1 ? '' : 's'}`);
    await refreshPlaces();
  }

  async function openPack() {
    const { open } = await import('@tauri-apps/plugin-dialog');
    const picked = await open({ multiple: false, title: 'Open a pack', filters: [{ name: 'Packs', extensions: ['mncp'] }] });
    if (typeof picked !== 'string') return;
    if (!opened.includes(picked)) opened.push(picked);
    sel = picked;
  }

  async function saveCopy() {
    if (!details) return;
    const { save } = await import('@tauri-apps/plugin-dialog');
    const to = await save({ title: 'Save .mncp', defaultPath: baseName(details.path), filters: [{ name: 'Packs', extensions: ['mncp'] }] });
    if (to) await library.copy([{ from: details.path, to, asFile: true }], `Saved ${baseName(to)}`);
  }

  function release(path: string) {
    handoff.release = { path };
    workspace.go('release');
  }

  const nextVersion = (v: string | null) => vWord(String((parseInt(v?.replace(/\D/g, '') ?? '', 10) || 0) + 1));

  const notice = $derived.by(() => {
    if (!details) return null;
    if (mine) {
      const take = stale.length
        ? `${stale.map((s) => `${s.name} ${s.version}`).join(', ')} ${stale.length === 1 ? 'is' : 'are'} newer than the copy in this pack. Releasing ${nextVersion(details.fileVersion)} of the pack takes ${stale.length === 1 ? 'it' : 'them'} in.`
        : 'Every file in this pack is the newest you have.';
      return { title: 'Release a new version', text: take, button: `Release ${nextVersion(details.fileVersion)}` };
    }
    if (row?.note) return { title: `${row.note.replace(' ready', '')} is in your folders`, text: 'A newer version of this pack is in your library folders: pick it in the list on the left.', button: null };
    if (details.updateUrl) return { title: 'Updates', text: `This pack takes its updates from ${details.updateUrl}. Runtimes look there for their players; Mistel downloads nothing. A new version you get comes as a new file.`, button: null };
    return { title: 'No update address', text: 'The author gave this pack no update address; a new version comes as a new file.', button: null };
  });

  const signer = (d: PackDetails) => (mine ? 'Mine' : d.signature === 'unsigned' ? 'Not signed' : (d.authors[0] ?? `key ${d.keyIds[0]?.slice(0, 8) ?? ''}`));
  const hashes = (d: PackDetails) => {
    const bad = d.files.filter((f) => f.status !== 'ok').length;
    return bad ? `${bad} of ${d.files.length} do not match` : 'hashes checked';
  };

  onMount(() => {
    library.start();
  });
</script>

{#snippet packButton(p: PackRow | { file: string; what: string; note: string; pack: { path: string } })}
  <button type="button" class="pk" class:on={p.pack.path === cur} aria-pressed={p.pack.path === cur} onclick={() => (sel = p.pack.path)}>
    <span class="two"><span class="mono file">{p.file}</span><span class="meta">{p.what}</span></span>
    {#if p.note}<span class="st ok">{p.note}</span>{/if}
  </button>
{/snippet}

<PageHeader title="Packs" sub={library.progress.scan ? 'Scanning your folders' : 'Several cheat files in one .mncp, signed once'}>
  <Button onclick={openPack}>Open a pack</Button>
  <Button variant="pri" keys="Ctrl Shift N" onclick={() => release('')}>New pack</Button>
</PageHeader>
<div class="body">
  <nav class="packs" aria-label="Packs">
    {#each groups as g (g.label)}
      <div class="meta glabel">{g.label}</div>
      {#each g.packs as p (p.pack.path)}{@render packButton(p)}{/each}
    {/each}
    {#if extra.length}
      <div class="meta glabel">Opened</div>
      {#each extra as path (path)}{@render packButton({ file: baseName(path), what: 'Not in your folders', note: '', pack: { path } })}{/each}
    {/if}
    {#if !list.length && !extra.length}
      <p class="note none">{library.error ?? (library.config.folders.length ? 'No packs in your library folders.' : 'Add your cheat folders in Settings, Folders.')}</p>
    {/if}
  </nav>
  <section class="contents">
    {#if details}
      <div class="ph">
        <div class="titleline"><span class="h2">{details.name}</span>{#if details.fileVersion}<span class="tag mono">{vWord(details.fileVersion)}</span>{/if}</div>
        {#if details.about}<span class="note">{details.about}</span>{/if}
      </div>
      <TableHead columns={COLS} labels={['Game', 'Version', 'Signed by', 'Fits your games']} />
      {#each files as f (f.file)}
        <Row columns={COLS} height={52}>
          <span class="two"><span class="gname">{f.game}</span><span class="meta mono">{f.file}</span></span>
          <span class="mono ver">{f.version}</span>
          <span class="signer">{f.signer}</span>
          <State fit={f.cell}>{f.fit}</State>
        </Row>
      {/each}
      <div class="more"><Button onclick={() => release(details!.path)}>Add files to the pack</Button></div>
    {:else if failed}
      <p class="note none">{failed}</p>
    {/if}
  </section>
  <aside class="insp">
    {#if details}
      <div class="sect">
        <span class="h3">Pack</span>
        <dl class="kv">
          <dt>Id</dt><dd class="mono id">{details.id ?? 'none'}</dd>
          <dt>Signed by</dt><dd>{signer(details)}</dd>
          <dt>Files</dt><dd>{details.files.length}, {hashes(details)}</dd>
          <dt>Size</dt><dd>{size(details.size)}</dd>
        </dl>
      </div>
      <div class="sect">
        <span class="h3">Put the cheats on</span>
        {#each library.config.targets as t (t.path)}
          <div class="target">
            <Checkbox bind:checked={() => !off[t.path], (v) => (off[t.path] = !v)} disabled={!!copying}>
              <span class="two"><span class="tname">{t.name}</span><span class="meta mono" title={t.path}>{t.path}</span></span>
            </Checkbox>
            <span class="st {placeStates[t.path]?.cls ?? 'mute'}">{placeStates[t.path]?.text ?? ''}</span>
          </div>
        {:else}
          <span class="note">No places yet. Add a device's cheats folder or an SD card in Settings, Runtimes and export.</span>
        {/each}
        {#if copying}
          <div class="copying"><span class="note">Copying {copying.done} of {copying.total}</span><Button onclick={() => library.cancel('copy')}>Stop</Button></div>
        {:else if library.config.targets.length}
          <Button variant="pri" disabled={!chosen.length} onclick={copy}>Copy to {chosen.length} place{chosen.length === 1 ? '' : 's'}</Button>
        {/if}
      </div>
      {#if notice}
        <div class="sect last">
          <span class="h3">{notice.title}</span>
          <span class="note">{notice.text}</span>
          <div class="btns">
            {#if notice.button}<Button onclick={() => release(details!.path)}>{notice.button}</Button>{/if}
            <Button onclick={saveCopy}>Save .mncp</Button>
          </div>
        </div>
      {/if}
    {/if}
  </aside>
</div>

<style>
  .body { flex: 1; min-height: 0; display: grid; grid-template-columns: 280px minmax(0, 1fr) 380px; }
  .packs { border-right: 1px solid var(--rule); overflow: auto; padding: 8px 0; }
  .glabel { padding: 12px 18px 4px; font-weight: 500; }
  .pk { display: flex; align-items: center; gap: 10px; width: 100%; padding: 8px 18px; border: 0; text-align: left; cursor: pointer; background: transparent; transition: background-color var(--t-fast) var(--ease); }
  .pk:hover { background: var(--wash); }
  .pk.on { background: var(--sel); }
  .two { display: flex; flex-direction: column; flex: 1; min-width: 0; }
  .file { font-size: 13px; font-weight: 500; }
  .contents { overflow: auto; display: flex; flex-direction: column; }
  .ph { padding: 16px 24px; border-bottom: 1px solid var(--rule); display: flex; flex-direction: column; gap: 4px; }
  .titleline { display: flex; align-items: baseline; gap: 10px; }
  .gname { font-weight: 500; }
  .ver, .id { font-size: 13px; }
  .id { overflow-wrap: anywhere; }
  .signer { color: var(--ink2); }
  .more { padding: 12px 24px; }
  .none { padding: 12px 18px; margin: 0; }
  .target { display: grid; grid-template-columns: minmax(0, 1fr) auto; gap: 10px; align-items: center; }
  .target > :global(.chk) { min-width: 0; }
  .tname { font-weight: 500; }
  .two .mono.meta { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .copying { display: flex; align-items: center; gap: 10px; }
  .last { border-bottom: 0; }
  .btns { display: flex; gap: 8px; }
  .insp :global(.btn.pri) { align-self: flex-start; }
</style>
