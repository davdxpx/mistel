<script lang="ts">
  import { onMount } from 'svelte';
  import { flip } from 'svelte/animate';
  import { fade } from 'svelte/transition';
  import Button from '../components/Button.svelte';
  import Checkbox from '../components/Checkbox.svelte';
  import Field from '../components/Field.svelte';
  import Icon from '../components/Icon.svelte';
  import PageHeader from '../components/PageHeader.svelte';
  import Select from '../components/Select.svelte';
  import { failureText } from '../convert/api';
  import { addDumps, pickFiles, pickFolder, pickFolders, queue } from '../convert/commands.svelte';
  import { codeChoices, whatOf } from '../convert/plan';
  import type { Item } from '../convert/queue.svelte';
  import ResultView from '../convert/ResultView.svelte';
  import { openPaths } from '../editor/tab';
  import { library } from '$lib/library/store.svelte';
  import { FAST, MID, ease, ms } from '$lib/motion';
  import { inTauri } from '$lib/status.svelte';
  import { toasts } from '$lib/toasts.svelte';

  /** Import and convert: files in on the left, what each cheat became on the right. */
  const item = $derived(queue.selectedItem);
  const results = $derived(item ? queue.resultsOf(item) : []);
  let pick = $state(0);
  const result = $derived(results[Math.min(pick, results.length - 1)] ?? null);
  const plain = $derived(item?.found?.sources.filter((s) => s.kind !== 'mncf') ?? []);
  const choices = $derived(item?.found ? codeChoices(item.found, item.choices, queue.dumps) : []);
  const need = $derived(item ? queue.need(item) : null);
  const waiting = $derived(queue.ready.length);
  let dragging = $state(false);

  $effect(() => {
    void queue.selected;
    pick = 0;
  });

  // The dumps are looked into again whenever the dump folders change.
  $effect(() => {
    void library.config.dumpFolders.length;
    void queue.refreshDumps();
  });

  onMount(() => {
    if (!inTauri) return;
    let stop: (() => void) | undefined;
    let gone = false;
    import('@tauri-apps/api/webview')
      .then(({ getCurrentWebview }) =>
        getCurrentWebview().onDragDropEvent((e) => {
          const p = e.payload;
          if (p.type === 'enter' || p.type === 'over') dragging = true;
          else if (p.type === 'leave') dragging = false;
          else {
            dragging = false;
            if (p.paths.length) void queue.add(p.paths);
          }
        }),
      )
      .then((un) => (gone ? un() : (stop = un)))
      .catch((e) => console.error('drag and drop is not available', e));
    return () => {
      gone = true;
      stop?.();
    };
  });

  function stateOf(it: Item): { text: string; cls: string } {
    switch (it.state) {
      case 'reading':
        return { text: 'Reading', cls: 'mute' };
      case 'running':
        return { text: it.progress ? `Converting ${it.progress.done} of ${it.progress.total}` : 'Converting', cls: 'mute' };
      case 'done':
        return { text: 'Done', cls: 'ok' };
      case 'merged':
        return { text: 'Merged in', cls: 'ok' };
      case 'failed':
        return { text: 'Did not convert', cls: 'bad' };
      case 'stopped':
        return { text: 'Stopped', cls: 'mute' };
      default:
        return queue.need(it) ? { text: 'Needs a choice', cls: 'warn' } : { text: 'Waiting', cls: 'mute' };
    }
  }

  function rowKey(e: KeyboardEvent, it: Item): void {
    if (e.key === 'Delete' && !queue.running) queue.remove(it.id);
  }

  async function saveTo(v: 'beside' | 'folder'): Promise<void> {
    if (v === 'folder') {
      const dir = await pickFolder('Pick the folder for the converted files');
      if (!dir) return;
      queue.settings.folder = dir;
    }
    queue.settings.saveTo = v;
    queue.saveSettings();
  }

  function setting<K extends 'values' | 'asm' | 'exclude' | 'merge'>(k: K, v: boolean): void {
    queue.settings[k] = v;
    queue.saveSettings();
  }

  async function backToAtmosphere(): Promise<void> {
    const r = result;
    if (!r) return;
    const folder = await pickFolder('Pick the folder for the Atmosphère cheat files (contents/<title ID>/cheats)');
    if (!folder) return;
    try {
      let b = await queue.back(r, folder, false);
      if (b.conflicts.length) {
        const { message } = await import('@tauri-apps/plugin-dialog');
        const one = b.conflicts.length === 1;
        const answer = await message(
          `${b.conflicts.join(', ')} ${one ? 'is' : 'are'} in that folder already, with other cheats. Replace ${one ? 'it' : 'them'}?`,
          { title: 'Replace cheat files', kind: 'warning', buttons: { ok: 'Replace', cancel: 'Cancel' } },
        );
        if (answer !== 'Replace' && answer !== 'Ok') return;
        b = await queue.back(r, folder, true);
      }
      const files = b.rows.filter((x) => x.path);
      const written = files.reduce((n, x) => n + x.written, 0);
      const same = files.reduce((n, x) => n + (x.same ?? 0), 0);
      const differ = files.reduce((n, x) => n + x.differ.length, 0);
      const skipped = files.reduce((n, x) => n + x.skipped.length, 0);
      const without = b.rows.filter((x) => x.reason).map((x) => x.build);
      const parts = [`Wrote ${files.map((x) => x.name).join(', ') || 'nothing'}: ${written} cheats`];
      const compared = files.filter((x) => x.same !== null);
      // cheats a build gets by their patterns, beyond what its own source had
      const extra = compared.reduce((n, x) => n + x.written - (x.same ?? 0) - x.differ.length, 0);
      if (compared.length) parts.push(`${same} with the same code as the source${differ ? `, ${differ} with other code` : ''}${extra > 0 ? `, ${extra} placed by their patterns` : ''}`);
      if (skipped) parts.push(`${skipped} left out (${files.flatMap((x) => x.skipped.map(([id, why]) => `${id}: ${why}`)).slice(0, 2).join('; ')})`);
      if (without.length) parts.push(`${without.join(', ')} name no main module`);
      const errors = b.rows.filter((x) => x.error).map((x) => `${x.name ?? x.build}: ${x.error}`);
      parts.push(...errors);
      toasts.show(parts.join('; '), errors.length ? 'bad' : differ || skipped ? 'warn' : 'ok');
    } catch (e) {
      toasts.show(failureText(e), 'bad');
    }
  }

  async function openInEditor(): Promise<void> {
    const r = result;
    if (!r) return;
    if (!r.saved) await queue.retrySave(r);
    const saved = queue.results.find((x) => x.id === r.id)?.saved;
    if (saved) openPaths([saved]);
    else toasts.show('The file is not saved yet: pick another place to save to', 'warn');
  }
</script>

<PageHeader title="Import and convert" sub="Every cheat comes in, with what it became and why">
  <Button disabled={!result} onclick={() => void backToAtmosphere()}>Back to Atmosphère, same code</Button>
  <Button variant="pri" disabled={!result} onclick={() => void openInEditor()}>Open in the editor</Button>
</PageHeader>

<div class="cols">
  <section class="left">
    <div class="sect">
      <div class="drop" class:dragging role="region" aria-label="Drop cheat files, folders or ZIPs here">
        <svg width="28" height="28" viewBox="0 0 28 28" aria-hidden="true"><path d="M14 19V5M8 11l6-6 6 6M5 19v4h18v-4" /></svg>
        <span class="words">
          <span class="big">Drop cheat files, folders or zips</span>
          <span class="meta">Several versions of one game become one file</span>
          <span class="meta picks">Or pick <button type="button" class="link" onclick={() => void pickFiles()}>files</button> or <button type="button" class="link" onclick={() => void pickFolders()}>a folder</button></span>
        </span>
      </div>
      {#each queue.items as it (it.id)}
        <div class="qrow" animate:flip={{ duration: ms(MID), easing: ease }} in:fade={{ duration: ms(FAST) }}>
          <button
            type="button"
            class="row q"
            class:on={queue.selected === it.id}
            aria-pressed={queue.selected === it.id}
            onclick={() => (queue.selected = it.id)}
            onkeydown={(e) => rowKey(e, it)}
          >
            <span class="names"><span class="mono qname">{it.name}</span><span class="meta">{it.found ? whatOf(it.found) : it.path}</span></span>
            <span class="st {stateOf(it).cls}">{stateOf(it).text}</span>
          </button>
          {#if it.state !== 'running'}
            <button type="button" class="x" aria-label="Take {it.name} out of the queue" title="Take out of the queue" disabled={queue.running} onclick={() => queue.remove(it.id)}><Icon name="close" size={14} /></button>
          {/if}
        </div>
      {/each}
    </div>

    <div class="sect">
      {#if item && choices.length}
        <Select
          label="Game code to check against"
          options={choices}
          disabled={queue.running || plain.length === 0}
          bind:value={() => (choices.some((c) => c.value === item.choices.code) ? item.choices.code : choices[0].value), (v) => queue.choose(item.id, { code: v })}
        />
      {:else}
        <Select label="Game code to check against" options={[{ value: 'none', label: 'Drop or pick files first' }]} value="none" disabled />
      {/if}
      {#if !library.config.dumpFolders.length || (need && /dump|game code/.test(need))}
        <span class="note">The game code comes from your dump folders: the code of each game version, from your own console.
          <button type="button" class="link" onclick={() => void addDumps()}>Add a dump folder</button></span>
      {/if}
      <div class="two">
        <Field label="Author if none is named" placeholder="Your name" bind:value={() => queue.settings.author, (v) => { queue.settings.author = v; queue.saveSettings(); }} />
        <Field
          label="Game version"
          mono
          placeholder={plain.length === 1 ? (plain[0].version ?? 'Not in its name') : plain.length ? 'Per file' : ''}
          disabled={!item || plain.length !== 1 || queue.running}
          bind:value={() => item?.choices.version ?? '', (v) => item && queue.choose(item.id, { version: v })}
        />
      </div>
      {#if item && (item.choices.gameId || need?.includes('title ID'))}
        <Field
          label="Title ID: the path does not say it"
          mono
          placeholder="0100000000000000"
          disabled={queue.running}
          bind:value={() => item.choices.gameId, (v) => queue.choose(item.id, { gameId: v.trim() })}
        />
      {/if}
      <Checkbox bind:checked={() => queue.settings.merge, (v) => setting('merge', v)}>Several versions of one game become one file</Checkbox>
      <Checkbox bind:checked={() => queue.settings.values, (v) => setting('values', v)}>movz and fmov become values the player sets</Checkbox>
      <Checkbox bind:checked={() => queue.settings.asm, (v) => setting('asm', v)}>Write the instruction beside each patch</Checkbox>
      <Checkbox bind:checked={() => queue.settings.exclude, (v) => setting('exclude', v)}>Leave out code the emulator rewrote</Checkbox>
      <Select
        label="Save the .mncf files"
        options={[
          { value: 'beside', label: 'Next to each source' },
          { value: 'folder', label: queue.settings.folder ? `In ${queue.settings.folder}` : 'In a folder you pick' },
        ]}
        disabled={queue.running}
        bind:value={() => queue.settings.saveTo, (v) => void saveTo(v as 'beside' | 'folder')}
      />
      {#if need}<span class="note warn-note">{need}</span>{/if}
      {#if queue.running}
        <Button class="go" keys="Esc" onclick={() => queue.stop()}>Stop after this file</Button>
      {:else}
        <Button class="go" variant="pri" keys="Ctrl Enter" disabled={!waiting} onclick={() => void queue.run()}>
          Convert {waiting} {waiting === 1 ? 'file' : 'files'}
        </Button>
      {/if}
    </div>

    <div class="sect reads">
      <span class="h3">Reads now</span>
      <span class="note">Atmosphère .txt, folders and zips; IPS and IPS32; IPSwitch .pchtxt; EdiZon notes; .mncf and .mncp</span>
      <span class="h3 next">Next, from other emulators</span>
      <span class="note">RetroArch .cht, PCSX2 .pnach, Dolphin Gecko and Action Replay, RPCS3 patch.yml, Xenia .toml, Cemu, PPSSPP CWCheat, Azahar, Cheat Engine tables</span>
    </div>
  </section>

  <section class="right">
    {#key `${item?.id}-${result?.id}`}
      <div class="fill" in:fade={{ duration: ms(FAST) }}>
        <ResultView {item} {result} {results} bind:pick />
      </div>
    {/key}
  </section>
</div>

<style>
  .cols { flex: 1; min-height: 0; display: grid; grid-template-columns: 360px minmax(0, 1fr); }
  .left { border-right: 1px solid var(--rule); overflow: auto; display: flex; flex-direction: column; }
  .right { overflow: auto; display: flex; flex-direction: column; }
  .fill { display: flex; flex-direction: column; flex: 1; }
  .drop { border: 1.5px dashed var(--rule2); border-radius: 6px; padding: 18px; display: flex; align-items: center; gap: 14px; background: var(--wash); transition: border-color var(--t-fast) var(--ease), background-color var(--t-fast) var(--ease); }
  .drop.dragging { border-color: var(--ink); background: var(--sel); }
  .drop path { stroke: var(--ink); stroke-width: 1.8; fill: none; stroke-linecap: round; stroke-linejoin: round; }
  .words { display: flex; flex-direction: column; flex: 1; }
  .big { font-weight: 600; }
  .picks { margin-top: 4px; }
  .qrow { position: relative; }
  .q { grid-template-columns: 1fr auto; padding: 8px 30px 8px 10px; min-height: 48px; border: 1px solid var(--rule); border-radius: var(--radius); }
  .names { display: flex; flex-direction: column; }
  .qname, .names .meta { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .qname { font-size: 13px; font-weight: 500; }
  .x { position: absolute; right: 6px; top: 50%; transform: translateY(-50%); width: 22px; height: 22px; display: grid; place-items: center; border: 0; border-radius: 4px; background: none; color: var(--ink3); cursor: pointer; opacity: 0; transition: opacity var(--t-fast) var(--ease), background-color var(--t-fast) var(--ease); }
  .qrow:hover .x, .x:focus-visible, .q.on + .x { opacity: 1; }
  .x:hover { background: var(--rule); color: var(--ink); }
  .x:disabled { display: none; }
  .two { display: grid; grid-template-columns: repeat(2, minmax(0, 1fr)); gap: 10px; }
  .link { border: 0; background: none; padding: 0; font: inherit; color: var(--ink); text-decoration: underline; cursor: pointer; }
  .warn-note { color: var(--warn); }
  .left :global(.go) { height: 38px; }
  .reads { border-bottom: 0; gap: 6px; }
  .next { margin-top: 6px; }
</style>
