<script lang="ts">
  import { onMount } from 'svelte';
  import Button from '../../components/Button.svelte';
  import Checkbox from '../../components/Checkbox.svelte';
  import Field from '../../components/Field.svelte';
  import InspectorSection from '../../components/InspectorSection.svelte';
  import Segment from '../../components/Segment.svelte';
  import State from '../../components/State.svelte';
  import type { Fit } from '../../components/FitCell.svelte';
  import { openSettings } from '$lib/settings/store.svelte';
  import { studio } from '$lib/studio/store.svelte';
  import { workspace } from '$lib/workspace.svelte';
  import SetupGate from './SetupGate.svelte';
  import { pickFile, pickFiles, pickFolder } from './pick';

  interface Props {
    onopenProject?: () => void;
  }

  let { onopenProject }: Props = $props();
  let viewTab = $state<'build' | 'diagnose' | 'port'>('build');

  onMount(() => {
    if (!studio.recompDoctorReport) void studio.loadRecompEnv();
    if (!studio.toolchainStatus) void studio.loadToolchainStatus();
  });

  function goEnginesSettings() {
    openSettings('engines');
    workspace.go('settings');
  }

  async function pickWorkDir() {
    const p = await pickFolder('Override local work folder (for .nup and ExeFS)');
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
  const activeProjectDir = $derived((studio.activeProject?.projectDir ?? studio.projectDir).trim());
  const firstGroup = $derived(probe?.groups[0] ?? null);
  const subTabs = [
    { value: 'build' as const, label: 'Build Game' },
    { value: 'diagnose' as const, label: 'Crash Log' },
    { value: 'port' as const, label: 'Port Update' },
  ];
</script>

{#if !studio.setupComplete && !studio.setupDismissed && !studio.activeProject}
  <SetupGate {onopenProject} />
{:else}
  <div class="ks-work">
    <section class="ks-left">
      <div class="ks-bar">
        <Segment options={subTabs} bind:value={viewTab} label="Game and Build views" />
        <span class="push"></span>
        {#if !studio.setupComplete}
          <Button class="sm" onclick={() => (studio.setupDismissed = false)}>Setup assistant</Button>
        {/if}
        <Button class="sm" onclick={goEnginesSettings}>Engines & Keys</Button>
      </div>

      <div class="ks-pad">
        {#if studio.recompError && !studio.problems.recomp}
          <div class="errline">{studio.recompError}</div>
        {/if}

        {#if viewTab === 'build'}
          <div class="ks-box">
            <div class="ks-bh">
              <span class="h3">Game Files</span>
              <span class="meta">.nsp, .xci, update .nsp, DLC, .nup</span>
              <span class="push"></span>
              {#if studio.recompInputs.length > 0}
                <Button class="sm" disabled={studio.recompBusy} onclick={() => void studio.probeSwitchFiles()}>
                  Re-read titles
                </Button>
              {/if}
              <Button variant="pri" class="sm" onclick={addGameFiles}>Add game files</Button>
            </div>
            <div class="ks-pad">
              {#if studio.recompInputs.length === 0}
                <span class="meta">
                  Pick your base .nsp or .xci file and any update (for example v1.0.4.nsp). Mistel detects the title automatically.
                </span>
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
                        {#if grp.dlcCount > 0} | dlc={grp.dlcCount}{/if}
                      </span>
                    </div>
                  {/each}
                </div>
              {/if}
            </div>
          </div>

          <div class="ks-box">
            <div class="ks-bh">
              <span class="h3">Prepare, Analyze & Build</span>
              <span class="meta push">{live ? 'Live mode' : 'Preview only'}</span>
            </div>
            <div class="ks-pad">
              <div class="ks-line">
                <Button
                  variant="pri"
                  disabled={studio.recompBusy || studio.recompInputs.length === 0}
                  onclick={() => void studio.runRecompIngest()}
                >
                  {live ? 'Prepare Game (.nup + ExeFS)' : 'Preview Prepare'}
                </Button>
                <Button disabled={studio.recompBusy} onclick={() => void studio.runRecompSurvey()}>
                  {live ? 'Analyze Game' : 'Preview Analysis'}
                </Button>
                <Button
                  disabled={studio.recompBusy || (studio.recompInputs.length === 0 && !ingest?.nupPath)}
                  onclick={() => void studio.runRecompPack()}
                >
                  {live ? 'Build Pack' : 'Preview Pack'}
                </Button>
                {#if ingest && !ingest.dryRun && ingest.extractedModules.length > 0}
                  <Button onclick={() => (studio.subView = 'init')}>Open in Kit Editor</Button>
                {/if}
              </div>

              <details class="advfold">
                <summary class="meta">
                  Options and work folder ({studio.effectiveWorkDir || 'auto'})
                </summary>
                <div class="advinner">
                  <div class="ks-pick">
                    <Field label="Work folder override" bind:value={studio.recompWorkDir} mono placeholder={studio.effectiveWorkDir || 'work/0100...'} />
                    <Button onclick={pickWorkDir}>Browse</Button>
                  </div>
                  <div class="grid2">
                    <Field label="Base Title ID (auto-detected)" bind:value={studio.recompBaseTitleId} mono placeholder="0100..." />
                    <div class="checks">
                      <Checkbox bind:checked={studio.recompExtractFonts}>Extract firmware fonts</Checkbox>
                      <Checkbox bind:checked={studio.recompAnyVersion}>Allow unverified update version</Checkbox>
                      <Checkbox bind:checked={studio.recompCodeOnly}>Code-only pack</Checkbox>
                    </div>
                  </div>
                </div>
              </details>

              {#if ingest}
                <div class="meta mono">
                  Output: {ingest.nupPath}
                  {#if ingest.extractedModules.length > 0} | modules: {ingest.extractedModules.join(', ')}{/if}
                  {#if ingest.mainBuildId16} | Build ID: {ingest.mainBuildId16}{/if}
                </div>
                {#if ingest.dryRun}
                  <pre class="ks-code">{ingest.plannedCommands.join('\n')}</pre>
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
                  Pack result: exit={pack.exitCode}
                  {#if pack.packPath} | {pack.packPath}{/if}
                </div>
                {#if pack.redLines.length > 0}
                  <pre class="ks-code">{pack.redLines.join('\n')}</pre>
                {/if}
              {/if}
            </div>
          </div>
        {:else if viewTab === 'diagnose'}
          <div class="ks-box">
            <div class="ks-bh">
              <span class="h3">Analyze Android Run Log</span>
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
        {:else}
          <div class="ks-box">
            <div class="ks-bh">
              <span class="h3">Port Kit to Game Update</span>
              <span class="meta push">
                {activeProjectDir ? `Project: ${activeProjectDir}` : 'Open a kit project first'}
              </span>
              <Button
                variant="pri"
                class="sm"
                disabled={studio.recompBusy || !studio.recompOldExefsDir.trim() || !studio.recompNewExefsDir.trim() || !activeProjectDir}
                onclick={() => void studio.runRecompPortUpdate()}
              >
                {live ? 'Port Update' : 'Preview Port'}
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
              <Field label="Target game version label (optional)" bind:value={studio.recompPortVersion} mono placeholder="1.0.4" />
              {#if portReport}
                <div class="meta mono">
                  Build IDs: {portReport.oldBuildId16 ?? 'unknown'} -> {portReport.newBuildId16 ?? 'unknown'}
                  | checks: {portReport.patchesAfter.matchedCount} matched, {portReport.patchesAfter.failedCount} failed
                </div>
                <pre class="ks-code">{portReport.buildTomlSnippet}</pre>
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
        {/if}
      </div>
    </section>

    <aside class="ks-insp">
      <InspectorSection title="Active Game & Tools" meta={activeEngine?.name ?? 'Peanuts Native'}>
        <dl class="kv">
          <dt>Game</dt><dd>{firstGroup?.name ?? studio.activeProject?.name ?? 'No game loaded'}</dd>
          <dt>Title ID</dt><dd class="ks-mono13">{(firstGroup?.appId ?? studio.recompBaseTitleId) || studio.activeProject?.titleId || '-'}</dd>
          <dt>Main Build ID</dt><dd class="ks-mono13">{ingest?.mainBuildId16 ?? studio.activeProject?.dump?.mainBuild ?? '-'}</dd>
          <dt>Work folder</dt><dd class="ks-mono13">{studio.effectiveWorkDir || 'Not set'}</dd>
          <dt>Build tools</dt>
          <dd>
            <State fit={studio.setupComplete ? 'ok' : 'warn'}>
              {studio.setupComplete ? 'Ready' : 'Setup incomplete'}
            </State>
          </dd>
        </dl>
        {#if !studio.setupComplete}
          <Button
            class="sm"
            disabled={studio.toolchainInstalling}
            onclick={() => void studio.installToolchain()}
          >
            {studio.toolchainInstalling ? 'Installing...' : 'Install / Repair Build Tools'}
          </Button>
        {/if}
      </InspectorSection>

      {#if guide}
        <InspectorSection title="CLI & Agent Guide" meta={guide.currentStage} collapsible open={false}>
          <div class="meta">Tool: <span class="mono">{guide.nextMcpTool}</span></div>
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
        </InspectorSection>
      {/if}
    </aside>
  </div>
{/if}

<style>
  .grid2 { display: grid; grid-template-columns: 1fr 1fr; gap: 10px; }
  .checks { display: flex; flex-direction: column; gap: 6px; justify-content: center; }
  .inputrow { grid-template-columns: minmax(0, 1fr) auto; }
  .checkrow { grid-template-columns: 120px minmax(0, 1fr); }
  .probebox { display: flex; flex-direction: column; gap: 6px; padding-top: 4px; }
  .errline { padding: 8px 10px; border: 1px solid var(--bad); border-radius: var(--radius); color: var(--bad); font-size: 12px; }
  .stageitem { padding: 9px 12px; border-bottom: 1px solid var(--rule); display: flex; flex-direction: column; gap: 3px; }
  .stageitem:last-child { border-bottom: 0; }
  .advfold { border-top: 1px solid var(--rule); padding-top: 8px; }
  .advfold summary { cursor: pointer; user-select: none; }
  .advinner { display: flex; flex-direction: column; gap: 10px; padding-top: 10px; }
</style>
