<script lang="ts">
  import { onMount, untrack } from 'svelte';
  import { slide } from 'svelte/transition';
  import Button from '../components/Button.svelte';
  import Checkbox from '../components/Checkbox.svelte';
  import Field from '../components/Field.svelte';
  import PageHeader from '../components/PageHeader.svelte';
  import Select from '../components/Select.svelte';
  import { docFor, reloadPath } from '../editor/docs.svelte';
  import { commands } from '$lib/commands.svelte';
  import { handoff } from '$lib/handoff.svelte';
  import { baseName, vWord } from '$lib/library/model';
  import { library } from '$lib/library/store.svelte';
  import { MID, ease, ms } from '$lib/motion';
  import { KIND_CLASS, KIND_WORD, packsHolding, signedWords, subline, takeIns } from '$lib/release/model';
  import { release, type TakeInFile } from '$lib/release/store.svelte';
  import { keyLabel, signable } from '$lib/settings/model';
  import { openSettings, settingsStore } from '$lib/settings/store.svelte';
  import { inTauri, status } from '$lib/status.svelte';
  import { toasts } from '$lib/toasts.svelte';
  import type { Tab } from '$lib/tabs/types';
  import { workspace } from '$lib/workspace.svelte';

  /** A new version of a cheat file or a pack: what changed, the checks a runtime makes, the keys, and the writing. */

  const own = $derived(settingsStore.keys);
  const p = $derived(release.preview);
  const o = $derived(release.opened);
  const version = $derived(p?.version || null);
  const title = $derived(release.active ? (version ? `Release ${vWord(version)}` : 'Release') : 'Release and sign');
  const sub = $derived(release.active ? subline(o, p?.previousVersion ?? null, p?.previousKeyIds ?? [], own, p?.previousSignature ?? null) : 'Sign a new version of a cheat file or a pack');
  const signing = $derived(release.keys.length > 0);
  const primary = $derived(`${signing ? 'Sign and release' : 'Release'}${version ? ` ${vWord(version)}` : ''}`);
  const usable = $derived(own.filter((k) => k.state === 'active' || k.state === 'handing-over'));
  const holding = $derived(o ? packsHolding(o, library.index, own) : []);
  const takes = $derived(release.pack ? takeIns(release.files, library.index) : []);
  const choice = $derived(
    release.previous ? release.choices.findIndex((c) => c.source.path === release.previous!.path && (c.source.inPack ?? null) === (release.previous!.inPack ?? null)) : -1,
  );
  const prevOptions = $derived([
    ...release.choices.map((c, i) => ({ value: String(i), label: c.label })),
    ...(choice === -1 && release.previous ? [{ value: 'picked', label: baseName(release.previous.inPack ?? release.previous.path) }] : []),
    // an opened pack is the version players have at least: a new version never starts over it from nothing
    ...(release.pack && release.opened ? [] : [{ value: 'none', label: 'None: a first version' }]),
    { value: 'pick', label: 'Pick a file...' },
  ]);
  const prevValue = $derived(choice >= 0 ? String(choice) : release.previous ? 'picked' : 'none');
  const fixable = $derived((p?.kept ?? []).filter((k) => !release.fixed.includes(k.id)));
  let fixPick = $state('');
  const FILL = { ok: 'var(--cell-ok)', warn: 'var(--cell-warn)', bad: 'var(--cell-bad)' } as const;

  async function dialogs() {
    if (!inTauri) {
      toasts.show('Picking files needs the Mistel window', 'warn');
      return null;
    }
    return import('@tauri-apps/plugin-dialog');
  }

  async function open(path: string, takeIn: TakeInFile | null = null) {
    await settingsStore.load();
    if (await release.open(path, settingsStore.keys, library.index, takeIn)) return;
    if (release.error) toasts.show(`Cannot release ${baseName(path)}: ${release.error}`, 'bad');
  }

  async function pickFile() {
    const d = await dialogs();
    const picked = await d?.open({ multiple: false, title: 'Release a cheat file', filters: [{ name: 'Cheat files', extensions: ['mncf'] }] });
    if (typeof picked === 'string') await open(picked);
  }

  async function pickPack() {
    const d = await dialogs();
    const picked = await d?.open({ multiple: false, title: 'Release a new version of a pack', filters: [{ name: 'Packs', extensions: ['mncp'] }] });
    if (typeof picked === 'string') await open(picked);
  }

  async function newPack(pick = false) {
    await settingsStore.load();
    let paths: string[] = [];
    if (pick) {
      const d = await dialogs();
      const picked = await d?.open({ multiple: true, title: 'Cheat files for the new pack', filters: [{ name: 'Cheat files', extensions: ['mncf'] }] });
      if (!picked) return;
      paths = Array.isArray(picked) ? picked : [picked];
    }
    release.startPack(paths, settingsStore.keys, settingsStore.settings.author);
  }

  async function addFiles() {
    const d = await dialogs();
    const picked = await d?.open({ multiple: true, title: 'Add cheat files to the pack', filters: [{ name: 'Cheat files', extensions: ['mncf'] }] });
    if (picked) release.addFiles(Array.isArray(picked) ? picked : [picked]);
  }

  async function choosePrevious(v: string) {
    if (v === 'none') return release.setPrevious(null, own);
    if (v === 'picked') return;
    if (v === 'pick') {
      const d = await dialogs();
      const ext = release.pack ? ['mncp'] : ['mncf', 'mncp'];
      const picked = await d?.open({ multiple: false, title: 'The version players have now', filters: [{ name: release.pack ? 'Packs' : 'Cheat files and packs', extensions: ext }] });
      if (typeof picked !== 'string') return;
      if (!release.pack && picked.toLowerCase().endsWith('.mncp')) {
        toasts.show('Pick the cheat file itself; a copy inside a pack in your library folders is offered in this list', 'info');
        return;
      }
      return release.setPrevious({ path: picked, inPack: null }, own);
    }
    const c = release.choices[Number(v)];
    if (c) release.setPrevious(c.source, own);
  }

  /** The editor's unsaved changes to the file go in first, or the release waits. */
  async function editorReady(): Promise<boolean> {
    const path = release.opened && !release.opened.pack ? release.opened.path : null;
    const tab = path ? (workspace.tabs.find((t) => t.kind === 'mncf' && (t as Tab<'mncf'>).data.path === path) as Tab<'mncf'> | undefined) : undefined;
    if (!tab?.dirty) return true;
    const d = await dialogs();
    const r = await d?.message(`${baseName(path!)} has changes in the editor that are not saved. Save them, so that they are in the release?`, {
      title: 'Unsaved changes',
      kind: 'warning',
      buttons: { ok: 'Save and release', cancel: 'Cancel' },
    });
    if (r !== 'Save and release' && r !== 'Ok' && r !== 'Yes') return false;
    return docFor(tab).save();
  }

  async function askReplace(path: string, there: string | null): Promise<boolean> {
    const d = await dialogs();
    const folder = path.slice(0, Math.max(path.lastIndexOf('/'), path.lastIndexOf('\\')));
    const r = await d?.message(
      `${baseName(path)} is in ${folder} already${there ? `, as ${vWord(there)}` : ''}. Replace it with ${vWord(version ?? '?')}?`,
      { title: 'Replace the file', kind: 'warning', buttons: { ok: 'Replace', cancel: 'Cancel' } },
    );
    return r === 'Replace' || r === 'Ok' || r === 'Yes';
  }

  async function folderFor(forced: boolean): Promise<string | null | undefined> {
    const out = settingsStore.settings.outputFolder;
    if (!forced && out) return out;
    const d = await dialogs();
    const picked = await d?.open({ directory: true, multiple: false, title: release.creating ? 'Where the new pack goes' : 'Save the release to a folder', defaultPath: out ?? undefined });
    return typeof picked === 'string' ? picked : undefined;
  }

  /** Signs and writes: over the file, or for a new pack into the folder for releases; `toFolder` also into a folder. */
  let going = false;

  async function go(toFolder: boolean) {
    // one release at a time, also while its questions are open
    if (!release.ready || going) return;
    going = true;
    try {
      if (!(await editorReady())) return;
      let folder: string | null = null;
      if (toFolder || release.creating) {
        const f = await folderFor(toFolder);
        if (f === undefined) return;
        folder = f;
      }
      const w = await release.release(folder, askReplace);
      if (!w) return;
      reloadPath(w.path);
      void library.scan();
      await release.reopen(w, settingsStore.keys, library.index);
    } finally {
      going = false;
    }
  }

  $effect(() => {
    const index = library.index;
    const keys = settingsStore.keys;
    untrack(() => release.withIndex(index, keys));
  });

  // the title bar says what is released, as the board has it
  $effect(() => {
    status.detail = { screen: 'release', text: release.active ? `${o?.fileName || p?.fileName || 'New pack'}${version ? `, release ${vWord(version)}` : ''}` : 'Release and sign' };
    return () => (status.detail = null);
  });

  // a file or pack handed over from Packs, the Library or the palette, also while the screen shows
  $effect(() => {
    const h = handoff.release;
    if (!h) return;
    handoff.release = null;
    untrack(() => void (h.path ? open(h.path, h.takeIn ?? null) : newPack(false)));
  });

  onMount(() => {
    library.start();
    void settingsStore.load();
    return commands.add(
      { id: 'release.sign', label: 'Sign and release', keys: 'Ctrl Enter', when: () => workspace.screen === 'release' && !workspace.active && release.ready, run: () => void go(false) },
      { id: 'release.folder', label: 'Release into a folder', when: () => workspace.screen === 'release' && !workspace.active && release.ready, run: () => void go(true) },
    );
  });
</script>

{#snippet square(state: 'ok' | 'warn' | 'bad')}
  <svg width="16" height="16" viewBox="0 0 16 16" aria-hidden="true">
    <rect width="16" height="16" rx="3" fill={FILL[state]} />
    {#if state === 'ok'}<path d="M4.5 8.2l2.3 2.2 4.7-4.8" stroke="#FFFFFF" stroke-width="1.8" fill="none" />
    {:else if state === 'warn'}<path d="M8 4v5M8 11.3v.2" stroke="#FFFFFF" stroke-width="1.8" fill="none" stroke-linecap="round" />
    {:else}<path d="M5 5l6 6M11 5l-6 6" stroke="#FFFFFF" stroke-width="1.8" fill="none" />{/if}
  </svg>
{/snippet}

<PageHeader {title} {sub}>
  {#if release.active}
    <Button onclick={() => release.close()} disabled={release.busy !== null}>Close</Button>
    <Button onclick={() => void go(true)} disabled={!release.ready}>Save to a folder</Button>
    <Button variant="pri" keys="Ctrl Enter" disabled={!release.ready} onclick={() => void go(false)}>{release.busy === 'write' ? 'Releasing' : primary}</Button>
  {:else}
    <Button onclick={pickPack}>Open a pack</Button>
    <Button onclick={() => void newPack(true)}>New pack</Button>
    <Button variant="pri" onclick={pickFile}>Open a cheat file</Button>
  {/if}
</PageHeader>

{#if !release.active}
  <div class="start">
    <div class="pick">
      <span class="h2">What to release</span>
      <span class="note">A cheat file gets its next version, with what changed since the version players have, the checks a runtime makes, and the keys you sign with. A pack gets the same for the files it holds.</span>
      {#if release.error}<span class="st bad">{release.error}</span>{/if}
      {#if release.busy === 'open'}<span class="note">Opening...</span>{/if}
    </div>
    {#if library.index}
      {@const files = library.index.files.filter((f) => !f.in_pack && !f.error).slice(0, 40)}
      {#if files.length}
        <div class="box mine">
          <div class="bh"><span class="h3">Cheat files in your library</span><span class="meta push">{files.length}</span></div>
          {#each files as f (f.path)}
            <button type="button" class="fr" onclick={() => void open(f.path)}>
              <span class="two"><span class="fname">{f.game_name ?? f.name}</span><span class="mono meta">{baseName(f.path)}</span></span>
              <span class="mono meta">{f.file_version ? vWord(f.file_version) : 'no version'}</span>
              <span class="meta">{signedWords(f.signature, f.key_ids, [], own)}</span>
            </button>
          {/each}
        </div>
      {/if}
    {/if}
  </div>
{:else}
  <div class="body">
    <section class="left">
      {#if release.pack}
        <div class="three">
          <Field label="Name of the pack" bind:value={() => release.name, (v) => { release.name = v; release.changed(); }} />
          <Field label="Authors, separated by commas" bind:value={() => release.authors, (v) => { release.authors = v; release.changed(); }} />
          <Field label="About, one line" bind:value={() => release.about, (v) => { release.about = v; release.changed(); }} />
        </div>
      {/if}
      <label class="f">What changed, in the words players read<textarea class="fld text" placeholder="Fits game version 1.1.0. Moon jump works again." bind:value={() => release.text, (v) => { release.text = v; release.changed(); }}></textarea></label>

      {#if release.pack}
        <div class="box">
          <div class="bh"><span class="h3">Files in the pack</span><span class="meta push">{release.files.length} file{release.files.length === 1 ? '' : 's'}</span></div>
          {#each release.files as f (f.path)}
            <div class="frow" transition:slide={{ duration: ms(MID), easing: ease }}>
              <span class="mono path">{f.path}</span>
              <span class="nm">{f.name}</span>
              <span class="mono meta">{f.version ? vWord(f.version) : ''}</span>
              {#if f.status !== 'ok'}<span class="st bad">{f.status === 'hash' ? 'Hash does not match' : f.status}</span>{:else}<span></span>{/if}
              <button type="button" class="x" aria-label="Take {f.path} out of the pack" onclick={() => release.removeFile(f.path)}>Take out</button>
            </div>
          {/each}
          {#each takes as t (t.path)}
            <div class="take" transition:slide={{ duration: ms(MID), easing: ease }}>
              <span class="note">{t.name} {vWord(t.to)} is newer than the copy in this pack{t.from ? ` (${vWord(t.from)})` : ''}.</span>
              <Button onclick={() => release.takeIn(t.path, t.source, t.to)}>Take it in</Button>
            </div>
          {/each}
          <div class="bf"><Button onclick={addFiles}>Add files</Button></div>
        </div>
      {/if}

      <div class="box">
        <div class="bh">
          <span class="h3">{p?.previousVersion ? `Since ${vWord(p.previousVersion)}, by ${release.pack ? 'file' : 'cheat id'}` : 'What changed'}</span>
          <span class="meta push">{p?.changes.length ?? 0} change{p?.changes.length === 1 ? '' : 's'}</span>
        </div>
        <div class="since">
          <span class="meta">The version players have now</span>
          <div class="sel"><Select ariaLabel="The version players have now" options={prevOptions} bind:value={() => prevValue, (v) => void choosePrevious(v)} /></div>
        </div>
        {#each p?.changes ?? [] as c (c.kind + c.id)}
          <div class="crow" transition:slide={{ duration: ms(MID), easing: ease }}>
            <span class={KIND_CLASS[c.kind]}>{KIND_WORD[c.kind]}</span>
            <span>{c.name}{#if c.kind === 'renamed' && c.was}, was {c.was}{:else if c.kind === 'changed' && c.was}, {c.was}{/if}</span>
            <span class="end">
              <span class="mono meta">{c.id}</span>
              {#if c.kind === 'renamed'}<button type="button" class="x" onclick={() => release.unmarkRenamed(c.id)}>Not renamed</button>{/if}
              {#if c.kind === 'fixed'}<button type="button" class="x" onclick={() => release.markFixed(c.id, false)}>Not fixed</button>{/if}
            </span>
          </div>
        {/each}
        {#each p?.hints ?? [] as h (h.removed)}
          <div class="hint" transition:slide={{ duration: ms(MID), easing: ease }}>
            <span class="note"><span class="mono">{h.removed}</span> was removed and <span class="mono">{h.added}</span> added, both named {h.name}.</span>
            <Button onclick={() => release.markRenamed(h.removed, h.added)}>Mark renamed</Button>
          </div>
        {/each}
        {#if fixable.length}
          <div class="fix">
            <span class="meta">Works again in this version</span>
            <div class="sel"><Select ariaLabel="A cheat or file that works again" options={[{ value: '', label: release.pack ? 'Pick a file' : 'Pick a cheat' }, ...fixable.map((k) => ({ value: k.id, label: k.name === k.id ? k.id : `${k.name} (${k.id})` }))]} bind:value={fixPick} /></div>
            <Button disabled={!fixPick} onclick={() => { release.markFixed(fixPick, true); fixPick = ''; }}>Mark fixed</Button>
          </div>
        {/if}
        <div class="note foot">
          {#if !release.previous}With no version that players have, the entry names no added or removed {release.pack ? 'files' : 'cheats'}.
          {:else}A {release.pack ? 'file' : 'cheat'} removed and one added with the same name? Mark it renamed, so what players set follows it.{/if}
        </div>
      </div>

      <div class="box">
        <div class="bh"><span class="h3">Sign with</span><button type="button" class="meta push link" onclick={() => openSettings('keys')}>Manage keys</button></div>
        {#each usable as k (k.key_id)}
          {@const isNew = own.some((x) => x.state === 'handing-over' && x.next === k.key_id)}
          <div class="krow">
            <Checkbox disabled={!signable(k)} bind:checked={() => release.keys.includes(k.key_id), (v) => release.flipKey(k.key_id, v)}>
              <span class="kname">{k.name}{isNew ? ', new' : ''}{k.keychain ? '' : ', the keychain does not answer'}</span>
            </Checkbox>
            <span class="mono meta">{keyLabel(k.key_id)}</span>
          </div>
        {:else}
          <div class="krow"><span class="note">You have no signing keys yet. An unsigned release is used like any other; to sign, make a key in Settings.</span></div>
        {/each}
        {#if p}<div class="note foot {p.keyNote.state === 'bad' ? 'bad' : ''}">{p.keyNote.text}</div>{/if}
      </div>

      {#if !(release.pack ? release.opened?.id : o?.id)}
        <Field label="Id, the same for every version" mono placeholder="example.org/your-cheats" bind:value={() => release.id, (v) => { release.id = v; release.changed(); }} />
      {/if}
      <Field label="The newest version lives at" mono placeholder="https://example.org/cheats/{p?.fileName || (release.pack ? 'pack.mncp' : 'file.mncf')}" bind:value={() => release.url, (v) => { release.url = v; release.changed(); }} />
      {#if release.error}<p class="st bad">{release.error}</p>{/if}
    </section>

    <aside class="insp">
      <div class="sect">
        <span class="h3">Checks before release</span>
        {#each p?.checks ?? [] as c (c.label)}
          <div class="check">
            <div class="cl">{@render square(c.state)}<span>{c.label}</span></div>
            {#each c.detail as line, i (i)}<span class="note detail">{line}</span>{/each}
          </div>
        {:else}
          <span class="note">{release.error ? 'Not worked out: see the note on the left.' : 'Working out the release...'}</span>
        {/each}
      </div>
      <div class="sect">
        <span class="h3">What players see in Peanuts Native</span>
        <div class="notice">
          <span class="nt">A newer version of these cheats: {vWord(version ?? '?')}</span>
          {#if release.text.trim()}<span class="nx">{release.text.trim()}</span>{:else}<span class="nx mute">The entry has no words: players see only the version.</span>{/if}
          {#if release.url.trim()}<span class="nl">Open the author's page</span>{/if}
        </div>
        <span class="note">Peanuts shows a notice and a link. Nothing is downloaded for the player.</span>
      </div>
      {#if holding.length}
        <div class="sect">
          <span class="h3">Also update a pack</span>
          {#each holding as h (h.path)}
            <div class="prow">
              <Checkbox disabled={!!release.packUse[h.path]} bind:checked={() => release.packs.includes(h.path), (v) => release.flipPack(h.path, v)}>
                <span class="mono pname">{h.name}</span>
              </Checkbox>
              <span class="meta">{h.from ? `${vWord(h.from)} to ${vWord(h.to)}` : vWord(h.to)}</span>
              {#if release.packUse[h.path]}<span class="note why">Not offered: {release.packUse[h.path]}.</span>{/if}
            </div>
          {/each}
          <Button onclick={() => workspace.go('packs')}>Open in Packs</Button>
        </div>
      {/if}
      {#if p?.notes.length}
        <div class="sect">
          <span class="h3">Good to know</span>
          {#each p.notes as n, i (i)}<span class="note">{n}</span>{/each}
        </div>
      {/if}
      {#if release.result}
        {@const r = release.result}
        <div class="sect last" transition:slide={{ duration: ms(MID), easing: ease }}>
          <span class="h3">Released {vWord(r.version)}</span>
          <span class="st ok"><i class="sq ok"></i>Read back and checked</span>
          {#each r.lines as l, i (i)}<span class="note mono small">{l}</span>{/each}
          <span class="note">Written to <span class="mono">{r.path}</span>{#if r.copy}, and a copy to <span class="mono">{r.copy}</span>{/if}.</span>
          {#if r.packs.length}<span class="note">Packs: {r.packs.map(([path, v]) => `${baseName(path)} ${vWord(v)}`).join(', ')}.</span>{/if}
          {#each r.packErrors as e, i (i)}<span class="st warn">{e}</span>{/each}
          {#if release.url.trim()}<span class="note">Put the file at {release.url.trim()}, so that runtimes find it.</span>{/if}
        </div>
      {/if}
    </aside>
  </div>
{/if}

<style>
  .body { flex: 1; min-height: 0; display: grid; grid-template-columns: minmax(0, 1fr) 420px; }
  .left { overflow: auto; padding: 18px 24px; display: flex; flex-direction: column; gap: 18px; }
  .text { height: 62px; padding: 8px 10px; resize: none; line-height: 1.45; }
  .three { display: grid; grid-template-columns: 1fr 1fr 1.4fr; gap: 12px; }
  .box { border: 1px solid var(--rule); border-radius: var(--radius); }
  .bh { display: flex; align-items: baseline; padding: 12px 14px; border-bottom: 1px solid var(--rule); }
  .bf { padding: 10px 14px; }
  .crow { display: grid; grid-template-columns: 90px 1fr auto; gap: 12px; align-items: center; padding: 9px 14px; border-bottom: 1px solid var(--rule); }
  .end { display: flex; gap: 10px; align-items: baseline; }
  .since, .fix { display: flex; align-items: center; gap: 12px; padding: 8px 14px; border-bottom: 1px solid var(--rule); background: var(--wash); }
  .since .meta, .fix .meta { white-space: nowrap; }
  .sel { flex: 1; max-width: 420px; }
  .sel :global(.fld) { height: 28px; font-size: 13px; }
  .hint, .take { display: flex; align-items: center; gap: 12px; padding: 9px 14px; border-bottom: 1px solid var(--rule); background: var(--warnbg); }
  .hint .note, .take .note { flex: 1; }
  .foot { padding: 10px 14px; }
  .foot.bad { color: var(--bad); }
  .krow { display: grid; grid-template-columns: minmax(0, 1fr) auto; gap: 10px; align-items: center; padding: 10px 14px; border-bottom: 1px solid var(--rule); }
  .kname { font-weight: 500; }
  .frow { display: grid; grid-template-columns: minmax(0, 1.2fr) minmax(0, 1fr) 50px auto auto; gap: 12px; align-items: center; padding: 9px 14px; border-bottom: 1px solid var(--rule); }
  .path { font-size: 13px; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .nm { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .x { border: 0; background: none; color: var(--ink3); cursor: pointer; font-size: 13px; padding: 2px 4px; }
  .x:hover { color: var(--bad); }
  .link { border: 0; background: none; cursor: pointer; text-decoration: underline; padding: 0; }
  .check { display: flex; flex-direction: column; gap: 3px; }
  .cl { display: flex; align-items: center; gap: 10px; }
  .detail { padding-left: 26px; }
  .notice { border: 1px solid var(--rule2); border-radius: 8px; padding: 14px; display: flex; flex-direction: column; gap: 4px; background: var(--wash); }
  .nt { font-weight: 700; }
  .nx { color: var(--ink2); }
  .nx.mute { color: var(--ink3); }
  .nl { text-decoration: underline; margin-top: 4px; }
  .prow { display: grid; grid-template-columns: minmax(0, 1fr) auto; gap: 10px; align-items: center; }
  .pname { font-size: 13px; }
  .why { grid-column: 1 / -1; }
  .insp :global(.btn) { align-self: flex-start; }
  .last { border-bottom: 0; }
  .small { font-size: 12px; }
  .start { flex: 1; min-height: 0; overflow: auto; padding: 24px; display: flex; flex-direction: column; gap: 22px; max-width: 980px; }
  .pick { display: flex; flex-direction: column; gap: 6px; }
  .mine { display: flex; flex-direction: column; }
  .fr { display: grid; grid-template-columns: minmax(0, 1fr) 90px minmax(0, 1fr); gap: 12px; align-items: center; padding: 9px 14px; border: 0; border-bottom: 1px solid var(--rule); background: none; text-align: left; cursor: pointer; transition: background-color var(--t-fast) var(--ease); }
  .fr:hover { background: var(--wash); }
  .two { display: flex; flex-direction: column; min-width: 0; }
  .fname { font-weight: 500; }
</style>
