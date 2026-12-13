<script lang="ts">
  import { onMount } from 'svelte';
  import Button from '../../components/Button.svelte';
  import Checkbox from '../../components/Checkbox.svelte';
  import Field from '../../components/Field.svelte';
  import InspectorSection from '../../components/InspectorSection.svelte';
  import State from '../../components/State.svelte';
  import type { Fit } from '../../components/FitCell.svelte';
  import { studio } from '$lib/studio/store.svelte';
  import { pickFile, pickFiles, pickFolder } from './pick';

  let repoPath = $state('');
  let keysPath = $state('');
  let fwPath = $state('');
  let pyPath = $state('');
  let nxPath = $state('');

  onMount(() => {
    void studio.loadRecompEnv();
  });

  $effect(() => {
    repoPath = studio.recompEnv.peanutsRepo ?? '';
    keysPath = studio.recompEnv.prodKeys ?? '';
    fwPath = studio.recompEnv.firmware ?? '';
    pyPath = studio.recompEnv.python ?? '';
    nxPath = studio.recompEnv.nximportCli ?? '';
  });

  function opt(s: string): string | null {
    const t = s.trim();
    return t.length ? t : null;
  }

  async function saveEnv() {
    await studio.saveRecompEnv({
      peanutsRepo: opt(repoPath),
      prodKeys: opt(keysPath),
      firmware: opt(fwPath),
      python: opt(pyPath),
      nximportCli: opt(nxPath),
      workRoot: opt(studio.recompWorkDir),
    });
  }

  async function pickRepo() {
    const p = await pickFolder('peanuts-native repository checkout');
    if (p) repoPath = p;
  }

  async function pickKeys() {
    const p = await pickFile('Local prod.keys (stays on this PC only)', [{ name: 'Switch keys', extensions: ['keys'] }]);
    if (p) keysPath = p;
  }

  async function pickFirmware() {
    const p = await pickFolder('Local Switch firmware folder');
    if (p) fwPath = p;
  }

  async function pickWorkDir() {
    const p = await pickFolder('Local recomp work folder (for .nup and ExeFS)');
    if (p) {
      studio.recompWorkDir = p;
      await studio.refreshRecompGuide();
    }
  }

  async function addGameFiles() {
    const files = await pickFiles('Switch base, update, DLC, or .nup files', [
      { name: 'Switch packages', extensions: ['nsp', 'xci', 'nsz', 'xcz', 'nup'] },
    ]);
    if (files.length) studio.addRecompInputs(files);
  }

  async function pickRunLog() {
    const p = await pickFile('Run log or bug-report archive', [
      { name: 'Logs', extensions: ['log', 'txt', 'zip'] },
    ]);
    if (p) studio.recompLogPath = p;
  }

  async function pickOldExefs() {
    const p = await pickFolder('Old ExeFS or dump folder');
    if (p) studio.recompOldExefsDir = p;
  }

  async function pickNewExefs() {
    const p = await pickFolder('New ExeFS or dump folder');
    if (p) studio.recompNewExefsDir = p;
  }

  function fmtOffset(off: number | null): string {
    return off === null ? '-' : `0x${off.toString(16).toUpperCase()}`;
  }

  function stageFit(status: string): Fit {
    if (status === 'done') return 'ok';
    if (status === 'current') return 'warn';
    if (status === 'blocked') return 'bad';
    return 'off';
  }

  const doc = $derived(studio.recompDoctorReport);
  const importerBuild = $derived(studio.recompBuildImporterReport);
  const probe = $derived(studio.recompProbeReport);
  const ingest = $derived(studio.recompIngestReport);
  const survey = $derived(studio.recompSurveyReport);
  const pack = $derived(studio.recompPackReport);
  const portReport = $derived(studio.recompPortReport);
  const diag = $derived(studio.recompDiagnoseReport);
  const guide = $derived(studio.recompGuide);
  const live = $derived(!studio.rehearseMode);
  const nximportMissing = $derived(
    Boolean(doc && doc.items.some((item) => item.id === 'nximport_cli' && !item.ok)),
  );
  const activeProjectDir = $derived((studio.activeProject?.projectDir ?? studio.projectDir).trim());
</script>

<div class="ks-work">
  <section class="ks-left">
    <div class="ks-bar">
      <span class="h3">Recomp Workbench</span>
      <span class="meta">Local keys, firmware, .nsp/.xci + updates -> .nup, survey, pack, log diagnosis</span>
      <span class="push"></span>
      <Button class="sm" disabled={studio.recompBusy} onclick={() => void studio.runRecompDoctor()}>
        Check doctor
      </Button>
      <Button variant="pri" class="sm" disabled={studio.recompBusy} onclick={() => void saveEnv()}>
        Save toolchain
      </Button>
    </div>

    <div class="ks-pad">
      {#if studio.recompError}
        <div class="errline">{studio.recompError}</div>
      {/if}

      <div class="ks-box">
        <div class="ks-bh">
          <span class="h3">1. Local toolchain and keys</span>
          <span class="meta push">Stored in local app config only; never exported to .pnk or git</span>
        </div>
        <div class="ks-pad">
          <div class="ks-pick">
            <Field label="peanuts-native repository" bind:value={repoPath} mono placeholder="path/to/peanuts-native" />
            <Button onclick={pickRepo}>Browse</Button>
          </div>
          <div class="grid2">
            <div class="ks-pick">
              <Field label="prod.keys (local only)" bind:value={keysPath} mono placeholder="~/.switch/prod.keys" />
              <Button onclick={pickKeys}>Browse</Button>
            </div>
            <div class="ks-pick">
              <Field label="Switch firmware folder or .zip (optional)" bind:value={fwPath} mono placeholder="firmware dir or zip" />
              <Button onclick={pickFirmware}>Browse</Button>
            </div>
          </div>
          <div class="grid2">
            <Field label="nximport_cli override (optional)" bind:value={nxPath} mono placeholder="auto from repo/.build" />
            <Field label="Python override (optional)" bind:value={pyPath} mono placeholder="auto from PATH" />
          </div>
          {#if doc}
            <div class="docgrid">
              {#each doc.items as item (item.id)}
                <div class="docpill">
                  <State fit={item.ok ? 'ok' : item.required ? 'bad' : 'off'}>{item.id}</State>
                  <span class="meta">{item.detail}</span>
                </div>
              {/each}
            </div>
            {#if doc.hasTitleKeysBeside}
              <div class="meta">Detected title.keys beside prod.keys.</div>
            {/if}
            {#if nximportMissing}
              <div class="ks-line">
                <span class="meta">nximport_cli binary is missing.</span>
                <Button
                  variant="pri"
                  class="sm"
                  disabled={studio.recompBusy}
                  onclick={() => void studio.buildRecompImporter()}
                >
                  {live ? 'Build nximport_cli' : 'Plan nximport_cli build'}
                </Button>
              </div>
            {/if}
          {/if}
          {#if importerBuild}
            <div class="meta mono">
              Build dir: {importerBuild.buildDir}
              {#if importerBuild.generator} | generator: {importerBuild.generator}{/if}
              {#if importerBuild.binaryPath} | binary: {importerBuild.binaryPath}{/if}
            </div>
            <pre class="ks-code">{importerBuild.plannedCommands.join('\n')}</pre>
            {#each importerBuild.warnings as w, idx (`imp-w-${idx}`)}
              <div class="meta">{w}</div>
            {/each}
          {/if}
        </div>
      </div>

      <div class="ks-box">
        <div class="ks-bh">
          <span class="h3">2. Switch game files (.nsp, .xci, update .nsp, .nup)</span>
          <span class="push"></span>
          <Button class="sm" onclick={addGameFiles}>Add files</Button>
          <Button
            variant="pri"
            class="sm"
            disabled={studio.recompBusy || studio.recompInputs.length === 0}
            onclick={() => void studio.probeSwitchFiles()}
          >
            Probe titles
          </Button>
        </div>
        <div class="ks-pad">
          {#if studio.recompInputs.length === 0}
            <span class="meta">Add base .nsp/.xci and any update .nsp (for example v1.0.4.nsp) or DLC containers.</span>
          {:else}
            {#each studio.recompInputs as inp (inp)}
              <div class="ks-bl inputrow">
                <span class="mono ks-hash">{inp}</span>
                <Button class="sm" onclick={() => studio.removeRecompInput(inp)}>Remove</Button>
              </div>
            {/each}
          {/if}
          {#if probe}
            <div class="probebox">
              {#each probe.groups as grp (grp.appId)}
                <div class="ks-line">
                  <State fit={grp.hasBase ? 'ok' : 'warn'}>{grp.appId}</State>
                  <span class="h3">{grp.name}</span>
                  <span class="meta mono">
                    base={grp.hasBase ? 'yes' : 'no'}
                    {#if grp.latestUpdateVersion !== null} | update={grp.latestUpdateVersion}{/if}
                    | dlc={grp.dlcCount}
                  </span>
                </div>
              {/each}
            </div>
          {/if}
        </div>
      </div>

      <div class="ks-box">
        <div class="ks-bh">
          <span class="h3">3. Ingest, Survey, and Pack</span>
          <span class="meta push">{live ? 'Live execution' : 'Rehearse plans commands cleanly'}</span>
        </div>
        <div class="ks-pad">
          <div class="ks-pick">
            <Field label="Local work directory (.nup and ExeFS)" bind:value={studio.recompWorkDir} mono placeholder="work/0100..." />
            <Button onclick={pickWorkDir}>Browse</Button>
          </div>
          <div class="grid2">
            <Field label="Base Title ID (optional auto-detect)" bind:value={studio.recompBaseTitleId} mono placeholder="0100..." />
            <div class="checks">
              <Checkbox bind:checked={studio.recompExtractFonts}>Extract firmware fonts</Checkbox>
              <Checkbox bind:checked={studio.recompAnyVersion}>Pack any update version</Checkbox>
              <Checkbox bind:checked={studio.recompCodeOnly}>Code-only pack</Checkbox>
            </div>
          </div>
          <div class="ks-line">
            <Button variant="pri" disabled={studio.recompBusy} onclick={() => void studio.runRecompIngest()}>
              {live ? 'Ingest (.nup + ExeFS)' : 'Plan ingest'}
            </Button>
            <Button disabled={studio.recompBusy} onclick={() => void studio.runRecompSurvey()}>
              {live ? 'Run survey' : 'Plan survey'}
            </Button>
            <Button disabled={studio.recompBusy} onclick={() => void studio.runRecompPack()}>
              {live ? 'Pack for Android' : 'Plan pack'}
            </Button>
            {#if ingest && !ingest.dryRun && ingest.extractedModules.length > 0}
              <Button onclick={() => (studio.subView = 'init')}>Next: Init Kit Project</Button>
            {/if}
          </div>

          {#if ingest}
            <pre class="ks-code">{ingest.plannedCommands.join('\n')}</pre>
            {#if ingest.extractedModules.length > 0}
              <div class="meta mono">
                Extracted: {ingest.extractedModules.join(', ')}
                {#if ingest.mainBuildId16} | Build ID: {ingest.mainBuildId16}{/if}
              </div>
            {/if}
          {/if}
          {#if survey}
            <div class="ks-box">
              {#each survey.checklist as item (item.area)}
                <div class="ks-bl checkrow">
                  <span class="h3">{item.area}</span>
                  <span>{item.summary}</span>
                  <span class="meta">{item.nextHint}</span>
                </div>
              {/each}
            </div>
            {#if survey.profileGuessLines?.length}
              <pre class="ks-code">{survey.profileGuessLines.join('\n')}</pre>
            {/if}
          {/if}
          {#if pack}
            <div class="meta mono">
              Pack exit={pack.exitCode}
              {#if pack.packPath} | output: {pack.packPath}{/if}
            </div>
            {#if pack.redLines.length > 0}
              <pre class="ks-code">{pack.redLines.join('\n')}</pre>
            {/if}
          {/if}
        </div>
      </div>

      <div class="ks-box">
        <div class="ks-bh">
          <span class="h3">4. Run log diagnosis (log_digest.py)</span>
          <span class="push"></span>
          <Button class="sm" onclick={pickRunLog}>Choose log</Button>
          <Button
            variant="pri"
            class="sm"
            disabled={studio.recompBusy || !studio.recompLogPath.trim()}
            onclick={() => void studio.runRecompDiagnose()}
          >
            Diagnose log
          </Button>
        </div>
        <div class="ks-pad">
          <div class="grid2">
            <Field label="Run log / folder / .zip" bind:value={studio.recompLogPath} mono placeholder="path/to/run.log" />
            <Field label="Optional adb logcat file" bind:value={studio.recompLogcatPath} mono placeholder="optional" />
          </div>
          {#if diag}
            <State fit={diag.ok ? 'ok' : 'bad'}>
              {diag.verdictLabel} ({diag.verdictKind})
              {#if diag.stageName} at stage {diag.stageNumber ?? '?'} {diag.stageName}{/if}
            </State>
            {#if diag.verdictSentence}
              <div class="meta">{diag.verdictSentence}</div>
            {/if}
            {#if diag.crashText}
              <div class="errline mono">{diag.crashText}</div>
            {/if}
            {#each diag.recommendedActions as act, idx (`${act.area}-${idx}`)}
              <div class="ks-bl checkrow">
                <span class="mono">{act.area}</span>
                <span>{act.action}</span>
                <span class="meta">{act.reason}</span>
              </div>
            {/each}
          {/if}
        </div>
      </div>

      <div class="ks-box">
        <div class="ks-bh">
          <span class="h3">5. Update Porting (old ExeFS to new ExeFS)</span>
          <span class="meta push">
            {activeProjectDir ? `Project: ${activeProjectDir}` : 'Open or init a kit project first'}
          </span>
          <Button
            variant="pri"
            class="sm"
            disabled={studio.recompBusy || !studio.recompOldExefsDir.trim() || !studio.recompNewExefsDir.trim() || !activeProjectDir}
            onclick={() => void studio.runRecompPortUpdate()}
          >
            {live ? 'Port Update' : 'Plan Port Update'}
          </Button>
        </div>
        <div class="ks-pad">
          <div class="grid2">
            <div class="ks-pick">
              <Field label="Old ExeFS / dump folder" bind:value={studio.recompOldExefsDir} mono placeholder="work/v1.0.0/exefs" />
              <Button onclick={pickOldExefs}>Browse</Button>
            </div>
            <div class="ks-pick">
              <Field label="New ExeFS / dump folder" bind:value={studio.recompNewExefsDir} mono placeholder="work/v1.0.4/exefs" />
              <Button onclick={pickNewExefs}>Browse</Button>
            </div>
          </div>
          <Field label="Target version label (optional)" bind:value={studio.recompPortVersion} mono placeholder="1.0.4" />
          {#if portReport}
            <div class="meta mono">
              Build IDs: {portReport.oldBuildId16 ?? 'unknown'} -> {portReport.newBuildId16 ?? 'unknown'}
              | patches check: {portReport.patchesAfter.matchedCount} matched, {portReport.patchesAfter.failedCount} failed
            </div>
            <pre class="ks-code">{portReport.buildTomlSnippet}</pre>
            {#if portReport.plannedCommands.length > 0}
              <pre class="ks-code">{portReport.plannedCommands.join('\n')}</pre>
            {/if}
            {#if portReport.portedItems.length > 0}
              <div class="ks-box">
                {#each portReport.portedItems as item, idx (`${item.id}-${idx}`)}
                  <div class="ks-bl checkrow">
                    <span class="mono">{item.id} ({item.method})</span>
                    <span class="mono">{fmtOffset(item.oldOffset)} -> {fmtOffset(item.newOffset)}</span>
                    <span class="meta">{item.detail}</span>
                  </div>
                {/each}
              </div>
            {/if}
            {#each portReport.warnings as w, idx (`port-w-${idx}`)}
              <div class="meta">{w}</div>
            {/each}
          {/if}
        </div>
      </div>
    </div>
  </section>

  <aside class="ks-insp">
    <InspectorSection
      title="Agent Recomp Rope"
      meta={guide ? guide.currentStage : 'Loading'}
    >
      {#if !guide}
        <span class="meta">Save or check local toolchain settings to compute the 7-stage recomp path.</span>
      {:else}
        <div class="meta">Current step: <span class="mono">{guide.currentStage}</span> ({guide.nextMcpTool})</div>
        <pre class="ks-code">{guide.nextCommand}</pre>
        <div class="ks-box">
          {#each guide.stages as st (st.id)}
            <div class="stageitem">
              <div class="ks-line">
                <State fit={stageFit(st.status)}>{st.id}</State>
                <span class="h3">{st.title}</span>
              </div>
              <div class="meta">{st.detail}</div>
            </div>
          {/each}
        </div>
      {/if}
    </InspectorSection>
  </aside>
</div>

<style>
  .grid2 { display: grid; grid-template-columns: 1fr 1fr; gap: 10px; }
  .checks { display: flex; flex-direction: column; gap: 6px; justify-content: center; }
  .docgrid { display: grid; grid-template-columns: 1fr 1fr; gap: 8px; }
  .docpill { padding: 8px 10px; border: 1px solid var(--rule); border-radius: var(--radius); display: flex; flex-direction: column; gap: 4px; }
  .inputrow { grid-template-columns: minmax(0, 1fr) auto; }
  .checkrow { grid-template-columns: 120px minmax(0, 1fr); }
  .probebox { display: flex; flex-direction: column; gap: 6px; padding-top: 4px; }
  .errline { padding: 8px 10px; border: 1px solid var(--bad); border-radius: var(--radius); color: var(--bad); font-size: 12px; }
  .stageitem { padding: 9px 12px; border-bottom: 1px solid var(--rule); display: flex; flex-direction: column; gap: 3px; }
  .stageitem:last-child { border-bottom: 0; }
</style>
