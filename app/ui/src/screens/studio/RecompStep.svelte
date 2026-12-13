<script lang="ts">
  import { onMount } from 'svelte';
  import Button from '../../components/Button.svelte';
  import Checkbox from '../../components/Checkbox.svelte';
  import Field from '../../components/Field.svelte';
  import InspectorSection from '../../components/InspectorSection.svelte';
  import State from '../../components/State.svelte';
  import type { Fit } from '../../components/FitCell.svelte';
  import { openSettings } from '$lib/settings/store.svelte';
  import { studio } from '$lib/studio/store.svelte';
  import { workspace } from '$lib/workspace.svelte';
  import { pickFile, pickFiles, pickFolder } from './pick';

  onMount(() => {
    if (!studio.recompDoctorReport) {
      void studio.loadRecompEnv();
    }
  });

  function goEnginesSettings() {
    openSettings('engines');
    workspace.go('settings');
  }

  async function pickWorkDir() {
    const p = await pickFolder('Override local recomp work folder (for .nup and ExeFS)');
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
  const activeEngine = $derived(
    studio.recompEngines.find((e) => e.active) ??
      studio.recompEngines.find((e) => e.id === (studio.recompEnv.activeEngine ?? 'peanuts')) ??
      null,
  );
  const keysOk = $derived(Boolean(doc?.items.some((i) => i.id === 'prod_keys' && i.ok)));
  const nximportMissing = $derived(
    Boolean(doc && doc.items.some((item) => item.id === 'nximport_cli' && !item.ok)),
  );
  const envReady = $derived(Boolean(doc?.readyForIngest && doc?.readyForPack));
  const activeProjectDir = $derived((studio.activeProject?.projectDir ?? studio.projectDir).trim());
</script>

<div class="ks-work">
  <section class="ks-left">
    <div class="ks-bar">
      <span class="h3">Source & Build</span>
      <span class="meta">
        {activeEngine?.name ?? 'Peanuts Native'}
        {studio.effectiveWorkDir ? ` | work: ${studio.effectiveWorkDir}` : ''}
      </span>
      <span class="push"></span>
      <Button class="sm" disabled={studio.recompBusy} onclick={() => void studio.runRecompDoctor()}>
        Recheck env
      </Button>
      <Button class="sm" onclick={goEnginesSettings}>
        Engines & Keys Settings
      </Button>
    </div>

    <div class="ks-pad">
      {#if studio.recompError}
        <div class="errline">{studio.recompError}</div>
      {/if}

      {#if !envReady}
        <div class="setup-banner">
          <div class="ks-line">
            <State fit="warn">Setup needed</State>
            <span class="h3">Global engine and keys live in Settings</span>
          </div>
          <span class="note">
            {#if !activeEngine?.connected}
              Connect the official {activeEngine?.name ?? 'Peanuts Native'} repository or link a local checkout.
            {/if}
            {#if !keysOk}
              Configure your local prod.keys once in Settings -> Engines and keys.
            {/if}
            {#if activeEngine?.connected && nximportMissing}
              Build nximport_cli once for Switch container probing and .nup creation.
            {/if}
          </span>
          <div class="ks-line">
            {#if activeEngine && !activeEngine.connected && activeEngine.officialRepo}
              <Button
                variant="pri"
                class="sm"
                disabled={studio.recompConnecting || studio.recompBusy}
                onclick={() => void studio.connectEngine({ engineId: activeEngine.id, setActive: true, dryRun: false })}
              >
                Connect official {activeEngine.name}
              </Button>
            {/if}
            {#if activeEngine?.connected && nximportMissing}
              <Button
                variant="pri"
                class="sm"
                disabled={studio.recompBusy}
                onclick={() => void studio.buildRecompImporter()}
              >
                {live ? 'Build nximport_cli' : 'Plan nximport_cli build'}
              </Button>
            {/if}
            <Button class="sm" onclick={goEnginesSettings}>Open Engines & Keys Settings</Button>
          </div>
          {#if importerBuild}
            <pre class="ks-code">{importerBuild.plannedCommands.join('\n')}</pre>
          {/if}
        </div>
      {:else if doc}
        <div class="envstrip">
          <State fit="ok">{activeEngine?.name ?? 'Engine ready'}</State>
          {#each doc.items as item (item.id)}
            <span class="pill meta" title={item.detail}>
              <i class="sq {item.ok ? 'ok' : item.required ? 'bad' : 'off'}"></i>
              {item.id}
            </span>
          {/each}
          {#if doc.hasTitleKeysBeside}
            <span class="meta">title.keys</span>
          {/if}
        </div>
      {/if}

      <div class="ks-box">
        <div class="ks-bh">
          <span class="h3">Game Containers</span>
          <span class="meta">.nsp, .xci, update .nsp, DLC, .nup</span>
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
          <span class="h3">Ingest, Survey, and Pack</span>
          <span class="meta push">{live ? 'Live execution' : 'Rehearse plans commands cleanly'}</span>
        </div>
        <div class="ks-pad">
          <div class="work-readout">
            <span class="meta">Workspace folder:</span>
            <span class="mono ks-hash">
              {studio.effectiveWorkDir || 'Not set yet (configure Default work folder in Settings -> Engines and keys)'}
            </span>
          </div>

          <details class="advfold">
            <summary class="meta">Override work folder, Title ID, and pack flags</summary>
            <div class="advinner">
              <div class="ks-pick">
                <Field label="Custom work directory override" bind:value={studio.recompWorkDir} mono placeholder={studio.effectiveWorkDir || 'work/0100...'} />
                <Button onclick={pickWorkDir}>Browse</Button>
              </div>
              <div class="grid2">
                <Field label="Base Title ID (auto-detected on probe)" bind:value={studio.recompBaseTitleId} mono placeholder="0100..." />
                <div class="checks">
                  <Checkbox bind:checked={studio.recompExtractFonts}>Extract firmware fonts</Checkbox>
                  <Checkbox bind:checked={studio.recompAnyVersion}>Pack any update version</Checkbox>
                  <Checkbox bind:checked={studio.recompCodeOnly}>Code-only pack</Checkbox>
                </div>
              </div>
            </div>
          </details>

          <div class="ks-line">
            <Button variant="pri" disabled={studio.recompBusy} onclick={() => void studio.runRecompIngest()}>
              {live ? 'Ingest (.nup + ExeFS)' : 'Plan ingest'}
            </Button>
            <Button disabled={studio.recompBusy} onclick={() => void studio.runRecompSurvey()}>
              {live ? 'Run survey' : 'Plan survey'}
            </Button>
            <Button disabled={studio.recompBusy} onclick={() => void studio.runRecompPack()}>
              {live ? 'Pack for target' : 'Plan pack'}
            </Button>
            {#if ingest && !ingest.dryRun && ingest.extractedModules.length > 0}
              <Button onclick={() => (studio.subView = 'init')}>Open in Project</Button>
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
          <span class="h3">Run Log Diagnosis</span>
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

      <details class="ks-box" open={Boolean(portReport)}>
        <summary class="ks-bh foldhead">
          <span class="h3">Update Porting (old ExeFS to new ExeFS)</span>
          <span class="meta push">
            {activeProjectDir ? `Project: ${activeProjectDir}` : 'Open a kit project when porting updates'}
          </span>
        </summary>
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
          <div class="ks-pick">
            <Field label="Target version label (optional)" bind:value={studio.recompPortVersion} mono placeholder="1.0.4" />
            <Button
              variant="pri"
              disabled={studio.recompBusy || !studio.recompOldExefsDir.trim() || !studio.recompNewExefsDir.trim() || !activeProjectDir}
              onclick={() => void studio.runRecompPortUpdate()}
            >
              {live ? 'Port Update' : 'Plan Port Update'}
            </Button>
          </div>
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
      </details>
    </div>
  </section>

  <aside class="ks-insp">
    <InspectorSection
      title="Workspace Checklist"
      meta={guide ? guide.currentStage : 'Ready'}
    >
      {#if !guide}
        <span class="meta">Configure engine and keys in Settings to track build readiness and next CLI commands.</span>
      {:else}
        <div class="meta">Focus: <span class="mono">{guide.currentStage}</span> ({guide.nextMcpTool})</div>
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
  .inputrow { grid-template-columns: minmax(0, 1fr) auto; }
  .checkrow { grid-template-columns: 120px minmax(0, 1fr); }
  .probebox { display: flex; flex-direction: column; gap: 6px; padding-top: 4px; }
  .errline { padding: 8px 10px; border: 1px solid var(--bad); border-radius: var(--radius); color: var(--bad); font-size: 12px; }
  .stageitem { padding: 9px 12px; border-bottom: 1px solid var(--rule); display: flex; flex-direction: column; gap: 3px; }
  .stageitem:last-child { border-bottom: 0; }
  .setup-banner { display: flex; flex-direction: column; gap: 8px; padding: 12px 14px; border: 1px solid var(--warnline); background: var(--warnbg); border-radius: var(--radius); }
  .envstrip { display: flex; align-items: center; gap: 10px; flex-wrap: wrap; padding: 8px 12px; border: 1px solid var(--rule); border-radius: var(--radius); background: var(--wash); }
  .pill { display: inline-flex; align-items: center; gap: 5px; font-size: 12px; font-family: var(--monof); }
  .work-readout { display: flex; align-items: baseline; gap: 8px; flex-wrap: wrap; }
  .advfold { border-top: 1px solid var(--rule); padding-top: 8px; }
  .advfold summary { cursor: pointer; user-select: none; }
  .advinner { display: flex; flex-direction: column; gap: 10px; padding-top: 10px; }
  .foldhead { cursor: pointer; list-style: none; }
</style>
