<script lang="ts">
  import { onMount } from 'svelte';
  import Button from '../../components/Button.svelte';
  import Field from '../../components/Field.svelte';
  import State from '../../components/State.svelte';
  import Head from './Head.svelte';
  import { studio } from '$lib/studio/store.svelte';
  import { pickFile, pickFolder } from '../studio/pick';

  let keysPath = $state('');
  let fwPath = $state('');
  let workRootPath = $state('');
  let pyPath = $state('');
  let nxPath = $state('');

  onMount(() => {
    void studio.loadRecompEnv();
    void studio.loadToolchainStatus();
  });

  $effect(() => {
    keysPath = studio.recompEnv.prodKeys ?? '';
    fwPath = studio.recompEnv.firmware ?? '';
    workRootPath = studio.recompEnv.workRoot ?? '';
    pyPath = studio.recompEnv.python ?? '';
    nxPath = studio.recompEnv.nximportCli ?? '';
  });

  function opt(s: string): string | null {
    const t = s.trim();
    return t.length ? t : null;
  }

  async function saveGlobal() {
    await studio.saveRecompEnv({
      ...studio.recompEnv,
      prodKeys: opt(keysPath),
      firmware: opt(fwPath),
      workRoot: opt(workRootPath),
      python: opt(pyPath),
      nximportCli: opt(nxPath),
    });
  }

  async function pickKeys() {
    const p = await pickFile('Select local prod.keys (stays on this PC only)', [{ name: 'Switch keys', extensions: ['keys'] }], keysPath || undefined);
    if (p) {
      keysPath = p;
      await saveGlobal();
    }
  }

  async function pickFirmwareFolder() {
    const p = await pickFolder('Select Switch firmware folder', fwPath || undefined);
    if (p) {
      fwPath = p;
      await saveGlobal();
    }
  }

  async function pickWorkRoot() {
    const p = await pickFolder('Select default recomp work folder', workRootPath || undefined);
    if (p) {
      workRootPath = p;
      await saveGlobal();
    }
  }

  async function linkLocalEngine(engineId: string) {
    const p = await pickFolder(`Locate local checkout for ${engineId}`);
    if (p) {
      await studio.connectEngine({ engineId, localPath: p, setActive: true, dryRun: false });
    }
  }

  async function connectOfficial(engineId: string) {
    await studio.connectEngine({ engineId, setActive: true, dryRun: false });
  }

  async function pickNximport() {
    const p = await pickFile('Select nximport_cli binary', [{ name: 'Executable', extensions: ['exe', 'bin', ''] }], nxPath || undefined);
    if (p) nxPath = p;
  }

  const tc = $derived(studio.toolchainStatus);
  const prog = $derived(studio.toolchainProgress);
  const doc = $derived(studio.recompDoctorReport);
  const importerBuild = $derived(studio.recompBuildImporterReport);
  const connectRep = $derived(studio.recompConnectReport);
  const nximportMissing = $derived(
    Boolean(doc && doc.items.some((item) => item.id === 'nximport_cli' && !item.ok)),
  );
  const peanutsConnected = $derived(
    studio.recompEngines.some((e) => e.id === 'peanuts' && e.connected),
  );
</script>

<Head
  title="Engines and keys"
  note="Configure target recomp engines, Mistel's managed build tools, and one-time global keys once for this PC. Nothing here is exported into .pnk kits, mods, or git repos."
/>

{#if studio.toolchainError || studio.recompError}
  <p class="st bad">{studio.toolchainError ?? studio.recompError}</p>
{/if}

<div class="sec-box">
  <div class="sec-hd">
    <span class="h3">Managed build tools (zero-install)</span>
    <State fit={tc?.ready ? 'ok' : tc?.envInstalled ? 'warn' : 'off'}>
      {tc?.ready ? 'Ready' : tc?.envInstalled ? 'Partial' : 'Not installed'}
    </State>
    <span class="meta push">Isolated Python 3.14, Git, CMake, MinGW GCC, and nximport_cli</span>
  </div>
  <div class="sec-pad">
    {#if tc}
      <div class="meta mono pathline">Folder: {tc.toolchainDir}</div>
      <div class="docgrid">
        <div class="docpill"><State fit={tc.pythonPath ? 'ok' : 'off'}>Python</State><span class="meta mono pathline">{tc.pythonPath ?? 'Not installed'}</span></div>
        <div class="docpill"><State fit={tc.gitPath ? 'ok' : 'off'}>Git</State><span class="meta mono pathline">{tc.gitPath ?? 'Not installed'}</span></div>
        <div class="docpill"><State fit={tc.cmakePath ? 'ok' : 'off'}>CMake</State><span class="meta mono pathline">{tc.cmakePath ?? 'Not installed'}</span></div>
        <div class="docpill"><State fit={tc.gccPath ? 'ok' : 'off'}>Compiler</State><span class="meta mono pathline">{tc.gccPath ?? 'Not installed'}</span></div>
        <div class="docpill"><State fit={tc.importerPath ? 'ok' : 'off'}>nximport_cli</State><span class="meta mono pathline">{tc.importerPath ?? 'Not built yet'}</span></div>
      </div>
    {/if}
    {#if studio.toolchainInstalling}
      <div class="row-actions">
        <State fit="warn">Step {prog?.step ?? 1} / {prog?.totalSteps ?? 5}</State>
        <span class="meta">{prog?.message ?? 'Installing...'}</span>
        <Button class="sm" onclick={() => void studio.cancelToolchainInstall()}>Cancel</Button>
      </div>
      {#if studio.toolchainLog.length > 0}
        <pre class="logbox">{studio.toolchainLog.slice(-6).join('\n')}</pre>
      {/if}
    {:else}
      <div class="row-actions">
        <Button variant="pri" disabled={studio.recompBusy} onclick={() => void studio.installToolchain()}>
          {tc?.ready ? 'Update / Repair Build Tools' : 'Install Engine & Build Tools automatically'}
        </Button>
      </div>
    {/if}
  </div>
</div>

<div class="sec-box">
  <div class="sec-hd">
    <span class="h3">Target engines</span>
    <span class="meta push">Mistel stays target-agnostic: connect Peanuts Native or future recomp targets.</span>
  </div>
  {#each studio.recompEngines as eng (eng.id)}
    <div class="eng-row">
      <div class="eng-main">
        <div class="eng-title">
          <span style="font-weight:600">{eng.name}</span>
          <State fit={eng.connected ? 'ok' : eng.status === 'planned' ? 'off' : 'warn'}>
            {eng.connected ? (eng.active ? 'active' : 'connected') : eng.status}
          </State>
          <span class="meta mono">{eng.id} (.{eng.format})</span>
        </div>
        <div class="meta">{eng.summary}</div>
        <div class="meta mono pathline">
          {eng.localPath ?? `Default clone location: ${eng.managedDefaultPath}`}
        </div>
      </div>
      <div class="eng-actions">
        {#if eng.officialRepo}
          <Button
            variant={eng.connected ? 'plain' : 'pri'}
            class="sm"
            disabled={studio.recompConnecting || studio.recompBusy}
            onclick={() => void connectOfficial(eng.id)}
          >
            {eng.connected ? 'Update official repo' : 'Connect official repo'}
          </Button>
        {/if}
        <Button
          class="sm"
          disabled={studio.recompConnecting || studio.recompBusy}
          onclick={() => void linkLocalEngine(eng.id)}
        >
          Link local folder
        </Button>
        {#if eng.connected && !eng.active}
          <Button class="sm" onclick={() => void studio.setActiveEngine(eng.id)}>Set active</Button>
        {/if}
      </div>
    </div>
  {/each}

  {#if connectRep}
    <div class="sec-foot mono meta">
      Last engine action: {connectRep.engineId} ({connectRep.action}) -> {connectRep.repoPath}
    </div>
  {/if}
</div>

<div class="sec-box">
  <div class="sec-hd">
    <span class="h3">Global keys, firmware, and work folder</span>
    <span class="meta push">Used automatically across Studio projects</span>
  </div>
  <div class="sec-pad">
    <div class="pick">
      <Field label="prod.keys (local only)" bind:value={keysPath} mono placeholder="~/.switch/prod.keys" />
      <Button onclick={() => void pickKeys()}>Browse</Button>
    </div>
    {#if doc?.hasTitleKeysBeside}
      <div class="meta">Detected title.keys beside prod.keys.</div>
    {/if}

    <div class="pick">
      <Field label="Switch firmware folder or .zip (optional)" bind:value={fwPath} mono placeholder="firmware folder or archive" />
      <Button onclick={() => void pickFirmwareFolder()}>Browse</Button>
    </div>

    <div class="pick">
      <Field label="Default recomp work folder (auto-scoped per Title ID)" bind:value={workRootPath} mono placeholder="path/to/mistel-work" />
      <Button onclick={() => void pickWorkRoot()}>Browse</Button>
    </div>

    <details class="adv">
      <summary class="meta">Advanced toolchain overrides (optional)</summary>
      <div class="adv-grid">
        <div class="pick">
          <Field label="nximport_cli binary override" bind:value={nxPath} mono placeholder="auto from active engine build" />
          <Button onclick={() => void pickNximport()}>Choose</Button>
        </div>
        <Field label="Python executable override" bind:value={pyPath} mono placeholder="auto from PATH" />
      </div>
    </details>

    <div class="row-actions">
      <Button variant="pri" disabled={studio.recompBusy} onclick={() => void saveGlobal()}>
        Save settings
      </Button>
      <Button disabled={studio.recompBusy} onclick={() => void studio.runRecompDoctor()}>
        Check environment
      </Button>
      {#if peanutsConnected && nximportMissing}
        <Button disabled={studio.recompBusy} onclick={() => void studio.buildRecompImporter(false)}>
          Build nximport_cli
        </Button>
      {/if}
    </div>

    {#if importerBuild}
      <div class="meta mono">
        Build {importerBuild.buildDir} {importerBuild.binaryPath ? `-> ${importerBuild.binaryPath}` : ''}
      </div>
    {/if}

    {#if doc}
      <div class="docgrid">
        {#each doc.items as item (item.id)}
          <div class="docpill">
            <State fit={item.ok ? 'ok' : item.required ? 'bad' : 'off'}>{item.id}</State>
            <span class="meta">{item.detail}</span>
          </div>
        {/each}
      </div>
    {/if}
  </div>
</div>

<style>
  .sec-box { border: 1px solid var(--rule); border-radius: var(--radius); max-width: 860px; }
  .sec-hd { display: flex; align-items: center; gap: 10px; padding: 12px 14px; border-bottom: 1px solid var(--rule); flex-wrap: wrap; }
  .sec-pad { padding: 14px; display: flex; flex-direction: column; gap: 12px; }
  .sec-foot { padding: 10px 14px; border-top: 1px solid var(--rule); background: var(--wash); }
  .eng-row { display: flex; align-items: center; gap: 14px; padding: 12px 14px; border-bottom: 1px solid var(--rule); flex-wrap: wrap; }
  .eng-row:last-child { border-bottom: 0; }
  .eng-main { flex: 1; min-width: 260px; display: flex; flex-direction: column; gap: 3px; }
  .eng-title { display: flex; align-items: center; gap: 8px; flex-wrap: wrap; }
  .eng-actions { display: flex; align-items: center; gap: 8px; flex-wrap: wrap; }
  .pathline { font-size: 12px; overflow-wrap: anywhere; }
  .pick { display: flex; gap: 8px; align-items: flex-end; }
  .pick > :global(:first-child) { flex: 1; }
  .row-actions { display: flex; align-items: center; gap: 10px; flex-wrap: wrap; }
  .adv { border-top: 1px solid var(--rule); padding-top: 10px; }
  .adv summary { cursor: pointer; user-select: none; }
  .adv-grid { display: flex; flex-direction: column; gap: 10px; padding-top: 10px; }
  .docgrid { display: grid; grid-template-columns: repeat(auto-fill, minmax(260px, 1fr)); gap: 8px; padding-top: 4px; }
  .docpill { padding: 8px 10px; border: 1px solid var(--rule); border-radius: var(--radius); display: flex; flex-direction: column; gap: 4px; }
  .logbox { font: 11px/1.5 var(--monof); background: var(--wash); border: 1px solid var(--rule); border-radius: var(--radius); padding: 8px 10px; margin: 0; white-space: pre-wrap; max-height: 120px; overflow: auto; color: var(--ink2); }
</style>
