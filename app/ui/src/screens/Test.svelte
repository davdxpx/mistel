<script lang="ts">
  import { tick, untrack } from 'svelte';
  import { fade } from 'svelte/transition';
  import Button from '../components/Button.svelte';
  import Select from '../components/Select.svelte';
  import Switch from '../components/Switch.svelte';
  import DeviceGate from './test/DeviceGate.svelte';
  import { commands } from '$lib/commands.svelte';
  import { handoff } from '$lib/handoff.svelte';
  import { FAST, ms } from '$lib/motion';
  import { inTauri } from '$lib/status.svelte';
  import { toasts } from '$lib/toasts.svelte';
  import { workspace } from '$lib/workspace.svelte';
  import { deviceLine, gameHead, logColour, playsOnCopy, pushLine, rowView, saveNote, startBlock } from '$lib/device/model';
  import { device } from '$lib/device/store.svelte';
  import type { CheatRow } from '$lib/device/types';
  import { settingsStore } from '$lib/settings/store.svelte';

  /** Files chosen here this session, besides the cheat files open in the editor. */
  let chosen = $state<string[]>([]);

  const gate = $derived(device.gate);
  const ready = $derived(gate?.kind === 'ready');
  const test = $derived(device.current);
  const head = $derived(test ? gameHead(test, device.fps) : null);
  const push = $derived(test ? pushLine(test) : null);
  const running = $derived(device.running);
  const blocked = $derived(test ? startBlock(test) : null);

  const fileName = (p: string) => p.split(/[\\/]/).pop() || p;
  const openFiles = $derived(workspace.tabs.filter((t) => t.kind === 'mncf').map((t) => (t.data as { path: string }).path));
  const sources = $derived([...new Set([...openFiles, ...chosen, ...(device.source ? [device.source.path] : [])])]);
  const sourceOptions = $derived(sources.map((p) => ({ value: p, label: fileName(p) })));
  const unsaved = $derived(workspace.tabs.some((t) => t.kind === 'mncf' && t.dirty && (t.data as { path: string }).path === device.source?.path));

  // a file the Library sends here to test, also one in a pack
  $effect(() => {
    const h = handoff.test;
    if (!h) return;
    handoff.test = null;
    untrack(() => {
      device.source = { path: h.file, inPack: h.inPack };
      device.game = null;
    });
  });

  // the open file in front, or the first open one, until the player picks
  $effect(() => {
    if (device.source) return;
    const front = workspace.activeTab?.kind === 'mncf' ? (workspace.activeTab.data as { path: string }).path : openFiles[0];
    if (front) device.source = { path: front, inPack: null };
  });

  // devices, the device's state, its log and the frame rate, each while it applies
  $effect(() => untrack(() => device.watchDevices()));
  $effect(() => {
    const key = device.targetKey + '#' + device.sourceKey;
    if (!ready || !key) return;
    return untrack(() => device.watchState());
  });
  $effect(() => {
    const serial = device.targetKey.split('|')[0];
    if (!serial) return;
    return untrack(() => device.followLog(serial));
  });
  $effect(() => {
    if (!running || !device.targetKey) return;
    return untrack(() => device.watchFps());
  });

  // choices of device and build where there are several
  const choices = $derived(
    (device.discovery?.devices ?? [])
      .filter((d) => d.reach === 'ready')
      .flatMap((d) => d.peanuts.filter((p) => p.debuggable).map((p) => ({ value: `${d.serial}|${p.package}`, label: deviceLine(d, p) }))),
  );
  let picked = $state('');
  $effect(() => {
    picked = device.targetKey;
  });
  $effect(() => {
    if (picked && picked !== device.targetKey) {
      const [serial, pkg] = picked.split('|');
      device.choose(serial, pkg);
    }
  });

  let sourcePick = $state('');
  $effect(() => {
    sourcePick = device.source?.path ?? '';
  });
  $effect(() => {
    if (sourcePick && sourcePick !== device.source?.path) device.source = { path: sourcePick, inPack: null };
  });

  let gamePick = $state('');
  $effect(() => {
    gamePick = device.game ?? test?.file.gameId ?? '';
  });
  $effect(() => {
    if (gamePick && test && test.file.games.length > 1 && gamePick !== (device.game ?? test.file.gameId)) device.game = gamePick;
  });

  async function chooseSource(): Promise<void> {
    if (!inTauri) return void toasts.show('Choosing files needs the Mistel window', 'warn');
    const { open } = await import('@tauri-apps/plugin-dialog');
    const p = await open({ title: 'Choose what to test', filters: [{ name: 'Cheat files and packs', extensions: ['mncf', 'mncp'] }] });
    if (typeof p === 'string') {
      if (!chosen.includes(p)) chosen.push(p);
      device.source = { path: p, inPack: null };
      device.game = null;
    }
  }

  async function chooseAdb(): Promise<void> {
    if (!inTauri) return void toasts.show('Choosing files needs the Mistel window', 'warn');
    const { open } = await import('@tauri-apps/plugin-dialog');
    const windows = navigator.userAgent.includes('Windows');
    const p = await open({ title: 'Choose adb', filters: windows ? [{ name: 'adb', extensions: ['exe'] }] : undefined });
    if (typeof p === 'string') device.chooseAdb(p);
  }

  /** Pushes; a newer copy on the device is replaced only once the player says so (it stays beside as .bak). */
  async function pushOrAsk(): Promise<void> {
    // Settings, Signing keys: ask before cheats of a key that is neither the player's nor trusted go to a device
    if (device.source && !(await settingsStore.mayPush(device.source.path, askUnknownKey))) return;
    const newer = test?.push.builds.some((b) => b.copy === 'newer') ?? false;
    if (newer && !(await askReplace())) return;
    const r = await device.push(newer);
    if (r === 'newer' && (await askReplace())) await device.push(true);
  }

  async function askUnknownKey(text: string): Promise<boolean> {
    if (!inTauri) return confirm(text);
    const { message } = await import('@tauri-apps/plugin-dialog');
    const r = await message(text, { title: 'A key you do not know', kind: 'warning', buttons: { ok: 'Send anyway', cancel: 'Cancel' } });
    return r === 'Send anyway' || r === 'Ok' || r === 'Yes';
  }

  async function askReplace(): Promise<boolean> {
    const text = 'The device has a newer copy of these cheats than your file: it was pushed from another file or computer since. Replace it? The copy on the device is kept beside the new one as .bak.';
    if (!inTauri) return confirm(text);
    const { message } = await import('@tauri-apps/plugin-dialog');
    const r = await message(text, { title: 'Replace the newer copy', kind: 'warning', buttons: { ok: 'Replace', cancel: 'Cancel' } });
    return r === 'Replace' || r === 'Ok' || r === 'Yes';
  }

  async function startStop(): Promise<void> {
    if (running && inTauri) {
      const { message } = await import('@tauri-apps/plugin-dialog');
      const name = test?.file.gameName ?? 'the game';
      const r = await message(`Stop ${name} on the device? Progress the game has not saved is lost.`, { title: 'Stop the game', kind: 'warning', buttons: { ok: 'Stop the game', cancel: 'Cancel' } });
      if (r !== 'Stop the game' && r !== 'Ok' && r !== 'Yes') return;
    }
    await device.startStop();
  }

  const view = (c: CheatRow) =>
    rowView(
      { ...c, on: c.key && device.pending.has(c.key) ? device.pending.get(c.key)! : c.on },
      { running, control: device.control, live: device.live, buildKnown: test?.build !== null, readable: test?.problem === null },
    );
  const rows = $derived(test ? test.cheats.map((c) => ({ c, v: view(c) })) : []);
  const saving = $derived(test ? test.cheats.filter((c) => c.touchesSave).length : 0);

  // the newest log line stays in view
  let logBox = $state<HTMLDivElement>();
  $effect(() => {
    void device.log.length;
    void tick().then(() => logBox?.scrollTo({ top: logBox.scrollHeight }));
  });

  $effect(() =>
    commands.add(
      { id: 'device.run', label: running ? 'Stop the game on the device' : 'Start the game on the device', keys: 'F5', when: () => ready && device.test !== null && blocked === null && device.busy === null, run: () => void startStop() },
      { id: 'device.push', label: 'Push to the device', keys: 'F6', when: () => ready && device.busy === null, run: () => void pushOrAsk() },
      { id: 'device.connect', label: 'Connect a device over the network', run: () => (device.connectOpen = !device.connectOpen) },
      { id: 'device.source', label: 'Choose a cheat file or pack to test', run: () => void chooseSource() },
    ),
  );
</script>

<div class="phead">
  <h1>Test on a device</h1>
  {#if gate && 'device' in gate}
    {#if choices.length > 1}
      <Select bind:value={picked} options={choices} />
    {:else}
      <span class="sub dev"><i class="dot" class:off={gate.device.reach !== 'ready'}></i>{deviceLine(gate.device, 'app' in gate ? gate.app : null)}</span>
    {/if}
  {:else}
    <span class="sub dev"><i class="dot off"></i>{gate?.kind === 'no-adb' ? 'adb not found' : 'No device'}</span>
  {/if}
  <span class="meta push">{ready ? (playsOnCopy(device.target?.package) ? 'Plays on a copy of your save' : "Plays on the game's own save") : ''}</span>
  <Button variant={running ? 'bad' : 'pri'} keys="F5" disabled={!ready || !test || blocked !== null || device.busy !== null} title={blocked ?? undefined} onclick={() => void startStop()}>
    {device.busy === 'start' ? 'Starting' : device.busy === 'stop' ? 'Stopping' : running ? 'Stop the game' : 'Start the game'}
  </Button>
</div>

<div class="body">
  <section class="list">
    {#if gate && !ready}
      <DeviceGate {gate} {chooseAdb} {chooseSource} />
    {:else if ready}
      {#if device.connectOpen && gate}<DeviceGate {gate} {chooseAdb} {chooseSource} />{/if}
      <div class="ghead">
        {#if head}<span class="h2">{head.title}</span><span class="meta">{head.meta}</span>{:else}<span class="meta">Reading the device</span>{/if}
      </div>
      <div class="bar">
        <Select bind:value={sourcePick} options={sourceOptions} />
        <Button onclick={() => void chooseSource()}>Choose file or pack</Button>
        {#if test && test.file.games.length > 1}
          <Select bind:value={gamePick} options={test.file.games.map((g) => ({ value: g.id, label: g.name ?? g.id }))} />
        {/if}
        {#if push}<span class="st {push.tone}">{push.text}</span>{/if}
        <Button variant="pri" keys="F6" class="push" disabled={device.busy !== null} onclick={() => void pushOrAsk()}>{device.busy === 'push' ? 'Pushing' : 'Push to the device'}</Button>
      </div>
      {#if device.error}<p class="note warn">{device.error}</p>{/if}
      {#if blocked}<p class="note">{blocked}</p>{/if}
      {#if test?.problem}<p class="note warn">The cheats folder on the device cannot be read: {test.problem}</p>{/if}
      {#if unsaved}<p class="note warn">This file has changes that are not saved: Push sends the file as it is saved.</p>{/if}
      {#if test && test.push.others.length}
        <p class="note">Peanuts also runs {test.push.others.length === 1 ? 'the source' : 'the sources'} {test.push.others.map((o) => `${o.name}${o.enabled ? '' : ' (off)'}`).join(', ')} for this game: a cheat of the same name gets the source's name after it.</p>
      {/if}
      {#if running && device.control === 'missing'}
        <p class="note">The switches show what the game reports. This Peanuts build cannot switch a cheat from a computer: use the in-game panel.</p>
      {/if}
      {#if test && !test.statusKnown}<p class="note">Peanuts has not said yet whether the game runs.</p>{/if}
      {#each rows as { c, v } (c.file + '/' + c.id)}
        <div class="row crow" in:fade={{ duration: ms(FAST) }}>
          <Switch on={v.on} label={c.name} disabled={v.disabled || device.busy !== null} title={v.why ?? undefined} onflip={(next) => void device.flip(c, next)} />
          <span class="nm"><span class="name">{c.name}</span><span class="st {v.tone} line">{v.line}</span></span>
          <span class="mono val">{v.value}</span>
        </div>
      {/each}
    {/if}
  </section>

  <aside class="insp">
    <div class="sect">
      <span class="h3">Monitors</span>
      {#if test && test.monitors.length}
        {@const cells = test.monitors.flatMap((m) => m.labels.map((l) => ({ m, l })))}
        <div class="mons" style="grid-template-columns:repeat({Math.min(cells.length, 3)}, minmax(0, 1fr))">
          {#each cells as { m, l }, i (m.id + i)}
            <div class="mon"><div class="mono big" aria-label="No value">–</div><div class="meta">{l}</div></div>
          {/each}
        </div>
        <p class="note">Peanuts does not read monitor values yet: its engine runs the file's writes and patches only.</p>
      {:else}
        <p class="note">{test ? 'This file has no monitors.' : 'The monitors of the file show here.'}</p>
      {/if}
    </div>
    <div class="sect logs">
      <div class="lhead"><span class="h3">What the runtime did</span><span class="meta push">{ready ? "from the device's log" : ''}</span></div>
      <div class="code log" bind:this={logBox}>
        {#each device.log as l, i (i)}<div style="color:{logColour(l.kind)}">{l.time}  {l.text}</div>{:else}<div class="meta">Nothing yet: the lines come when the game loads its cheats.</div>{/each}
      </div>
    </div>
    <div class="sect two">
      <div><div class="h3">Crash guard</div><div class="note">Peanuts on Android has none yet: a cheat that was on in a crash is on again at the next start. Switch it off in the in-game panel first.</div></div>
      <div><div class="h3">Save backup</div><div class="note">{saveNote(device.target?.package, device.copyAt, test ? saving : null)}</div></div>
    </div>
  </aside>
</div>

<style>
  .dev { display: flex; align-items: center; gap: 8px; }
  .dev .dot { background: var(--cell-ok); }
  .dev .dot.off { background: var(--ink3); }
  .phead :global(.sel) { width: auto; min-width: 280px; }
  .body { flex: 1; min-height: 0; display: grid; grid-template-columns: minmax(0, 1fr) 480px; }
  .list { overflow: auto; }
  .ghead { display: flex; align-items: baseline; gap: 10px; padding: 14px 24px; border-bottom: 1px solid var(--rule); }
  .bar { display: flex; align-items: center; gap: 10px; padding: 10px 24px; border-bottom: 1px solid var(--rule); }
  .bar :global(.sel) { width: auto; max-width: 260px; }
  .bar :global(.push) { margin-left: auto; }
  .bar .st { white-space: normal; flex: 1 1 auto; min-width: 0; }
  .bar :global(.btn), .bar :global(.sel) { flex-shrink: 0; }
  .note { margin: 0; padding: 10px 24px; border-bottom: 1px solid var(--rule); }
  .note.warn { color: var(--warn); background: var(--warnbg); }
  .crow { grid-template-columns: 36px minmax(0, 1fr) auto; cursor: default; min-height: 54px; }
  .crow:hover { background: none; }
  .nm { display: flex; flex-direction: column; min-width: 0; }
  .name { font-weight: 500; }
  .line { font-size: 13px; white-space: normal; }
  .val { font-size: 13px; color: var(--ink2); }
  .mons { display: grid; border: 1px solid var(--rule); border-radius: 5px; }
  .mon { padding: 10px 12px; border-right: 1px solid var(--rule); }
  .mon:nth-child(3n), .mon:last-child { border-right: 0; }
  .mon:nth-child(n + 4) { border-top: 1px solid var(--rule); }
  .big { font-size: 22px; font-weight: 500; color: var(--ink3); }
  .insp .note { padding: 0; border: 0; }
  .logs { flex: 1; min-height: 0; }
  .lhead { display: flex; align-items: baseline; }
  .log { flex: 1; min-height: 0; white-space: normal; line-height: 1.85; }
  .two { border-bottom: 0; display: grid; grid-template-columns: repeat(2, minmax(0, 1fr)); gap: 12px; }
</style>
