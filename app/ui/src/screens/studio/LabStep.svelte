<script lang="ts">
  import Button from '../../components/Button.svelte';
  import Field from '../../components/Field.svelte';
  import InspectorSection from '../../components/InspectorSection.svelte';
  import ScreenFillCanvas from '../../components/ScreenFillCanvas.svelte';
  import Segment from '../../components/Segment.svelte';
  import State from '../../components/State.svelte';
  import TableHead from '../../components/TableHead.svelte';
  import { device } from '$lib/device/store.svelte';
  import {
    deviceReportDraft,
    labTargetLabel,
    passDelta,
    previousPass,
    SMOKE_ASPECT_PRESETS,
    SMOKE_DURATION_PRESETS,
    validationHeadline,
  } from '$lib/studio/model';
  import { studio } from '$lib/studio/store.svelte';
  import type { DeviceReportDraft, SmokeAspectRun } from '$lib/studio/types';
  import { pickFile } from './pick';

  /**
   * Step 4: play the kit on every screen shape on a save copy, see each pass as a picture (with the display plan over
   * it, next to 16:9, or before and after new seeds), pull seeds, and add a confirmed device report.
   */
  const run = $derived(studio.currentRun);
  const pass = $derived<SmokeAspectRun | null>(run?.runs[studio.labPassIndex] ?? run?.runs[0] ?? null);
  const prevPass = $derived(run && pass ? previousPass(studio.labRuns, studio.labRunIndex, pass.aspect) : undefined);
  const refPass = $derived(run?.runs.find((r) => r.aspect === '16:9') ?? null);
  const plan = $derived(pass ? studio.labPlans[pass.aspect] ?? null : null);
  const target = $derived(studio.labTargets.find((t) => t.id === studio.labSelectedTargetId) ?? null);
  const live = $derived(!studio.rehearseMode);
  const COLS = '100px 70px minmax(0,1fr) 140px 90px 150px';
  const viewOptions = $derived([
    { value: 'shot' as const, label: 'Picture' },
    { value: 'grid' as const, label: 'Safe area' },
    { value: 'compare' as const, label: 'Next to 16:9' },
    { value: 'loop' as const, label: 'Before and after seeds' },
  ]);
  const secondsOptions = SMOKE_DURATION_PRESETS.map((s) => ({ value: String(s), label: `${s} s` }));
  let draft = $state<DeviceReportDraft | null>(null);

  $effect(() => {
    if (studio.labView === 'grid' && pass) void studio.planForAspect(pass.aspect);
  });

  $effect(() => {
    if (!studio.labAdb && !studio.labDiscovering) void studio.discoverLab(device.adb);
  });

  function img(p: SmokeAspectRun | null | undefined): string | null {
    return p?.screenshotPath ? (studio.labImages[p.screenshotPath] ?? null) : null;
  }

  function file(p: SmokeAspectRun | null | undefined): string {
    return p?.screenshotPath?.split(/[\\/]/).slice(-2).join('/') ?? 'no screenshot';
  }

  function proposeReport() {
    if (!pass || pass.fpsAvg === null) return;
    draft = deviceReportDraft({
      device: target?.metadata?.model ?? target?.label ?? 'Test device',
      gameVersion: studio.dumpLink?.matchedVersion ?? studio.activeProject?.builds[0] ?? studio.initVersion,
      kitVersion: studio.activeProject?.version ?? null,
      pass,
      today: new Date().toISOString().slice(0, 10),
    });
  }

  async function addReport() {
    if (draft && (await studio.addCompatReport(draft))) draft = null;
  }

  async function pickArtifact() {
    const p = await pickFile('A .pnk kit to push', [{ name: 'Peanuts Native Kit', extensions: ['pnk'] }]);
    if (p) studio.labArtifactPath = p;
  }

  function logClass(line: string): string {
    const l = line.toLowerCase();
    if (l.includes('error') || l.includes('fatal') || l.includes('crash')) return 'bad';
    if (l.includes('missing') || l.includes('shader') || l.includes('warn')) return 'warn';
    return '';
  }
</script>

<div class="ks-work">
  <section class="ks-left">
    <div class="ks-bar">
      <span class="note" style="font-weight:500">Shapes</span>
      <div class="ks-chips">
        {#each SMOKE_ASPECT_PRESETS as a (a)}
          <button type="button" class="ks-chip" class:on={studio.labSmokeAspects.includes(a)} aria-pressed={studio.labSmokeAspects.includes(a)} onclick={() => studio.toggleSmokeAspect(a)}>{a}</button>
        {/each}
      </div>
      <Segment options={secondsOptions} bind:value={studio.labSmokeSeconds} label="Seconds per shape" />
      <span class="push"></span>
      <Field aria-label="Kit to push" mono placeholder="kit.pnk" style="width:220px" bind:value={studio.labArtifactPath} />
      <Button onclick={pickArtifact}>Browse</Button>
      <Button disabled={studio.labPushing || !studio.labSelectedTargetId} onclick={() => void studio.pushLabArtifact(device.adb)}>
        {studio.labPushing ? 'Pushing' : live ? 'Push kit' : 'Plan push'}
      </Button>
    </div>
    {#if studio.labPushReport}
      <div class="ks-pad" style="padding-bottom:0">
        <State fit="ok">{studio.labPushReport.dryRun ? 'Push planned' : 'Staged on the test build'}, SHA-256 {studio.labPushReport.sha256.slice(0, 12)} checked after copy</State>
      </div>
    {/if}

    {#if run && pass}
      <div class="ks-pad">
        <div class="ks-line">
          <span class="h3">Run {studio.labRunIndex + 1} of {studio.labRuns.length}, {pass.aspect}</span>
          {#if studio.labRuns.length > 1}
            <Button class="sm" disabled={studio.labRunIndex <= 0} onclick={() => (studio.labRunIndex -= 1)}>Earlier run</Button>
            <Button class="sm" disabled={studio.labRunIndex >= studio.labRuns.length - 1} onclick={() => (studio.labRunIndex += 1)}>Later run</Button>
          {/if}
          <span class="push"></span>
          <Segment options={viewOptions} bind:value={studio.labView} label="Screenshot view" />
        </div>
        {#if studio.labView === 'compare'}
          <div class="ks-viewer two">
            <figure>{#if img(refPass)}<img class="ks-shot" src={img(refPass)} alt="16:9 pass" />{:else}<div class="ks-noshot">No 16:9 pass in this run</div>{/if}<figcaption><span class="mono">16:9 reference</span><span class="push meta mono">{file(refPass)}</span></figcaption></figure>
            <figure>{#if img(pass)}<img class="ks-shot" src={img(pass)} alt="{pass.aspect} pass" />{:else}<div class="ks-noshot">No screenshot</div>{/if}<figcaption><span class="mono">{pass.aspect}</span><span class="push meta mono">{file(pass)}</span></figcaption></figure>
          </div>
        {:else if studio.labView === 'loop'}
          <div class="ks-viewer two">
            <figure>{#if img(prevPass)}<img class="ks-shot" src={img(prevPass)} alt="earlier run" />{:else}<div class="ks-noshot">{prevPass ? 'No screenshot' : 'Run again after pulling seeds'}</div>{/if}<figcaption><span class="mono">earlier run, {prevPass ? prevPass.missingShaders.length : '-'} missing shaders</span></figcaption></figure>
            <figure>{#if img(pass)}<img class="ks-shot" src={img(pass)} alt="this run" />{:else}<div class="ks-noshot">No screenshot</div>{/if}<figcaption><span class="mono">this run, {pass.missingShaders.length} missing shaders</span></figcaption></figure>
          </div>
        {:else if studio.labView === 'grid'}
          <figure class="ks-viewer">
            {#if plan}<ScreenFillCanvas report={plan} image={img(pass)} ghosts={false} maxHeight={420} />{:else}<div class="ks-noshot">{studio.screenTomlPath ? 'Planning this shape' : 'No display rules in the project'}</div>{/if}
            <figcaption><span class="mono">{pass.aspect}, safe area and panes over the picture</span><span class="push meta mono">{file(pass)}</span></figcaption>
          </figure>
        {:else}
          <figure class="ks-viewer">
            {#if img(pass)}<img class="ks-shot" src={img(pass)} alt="{pass.aspect} pass" />{:else}<div class="ks-noshot">No screenshot for this pass</div>{/if}
            <figcaption><span class="mono">{pass.aspect}, as the player sees it</span><span class="push meta mono">{file(pass)}</span></figcaption>
          </figure>
        {/if}
      </div>
      <TableHead columns={COLS} labels={['Screenshot', 'Shape', 'Frame rate, avg / 1% low', 'Missing shaders', 'Errors', 'Since the last run']} />
      {#each run.runs as r, i (r.aspect)}
        {@const d = passDelta(previousPass(studio.labRuns, studio.labRunIndex, r.aspect), r)}
        <button type="button" class="row" class:on={i === studio.labPassIndex} style="grid-template-columns:{COLS};min-height:64px" onclick={() => (studio.labPassIndex = i)}>
          {#if img(r)}<img class="ks-thumb" src={img(r)} alt="" />{:else}<span class="ks-thumb none"></span>{/if}
          <span class="mono">{r.aspect}</span>
          <span class="ks-mono13">{r.fpsAvg === null ? 'planned' : `${r.fpsAvg.toFixed(1)} / ${r.fpsP1?.toFixed(1) ?? '-'}`}</span>
          {#if r.missingShaders.length}<State fit="warn">{r.missingShaders.length}</State>{:else}<State fit="ok">0</State>{/if}
          {#if r.errorLines.length}<State fit="bad">{r.errorLines.length}</State>{:else}<span>0</span>{/if}
          <span class="meta">{d ? (d.missingFewer > 0 ? `${d.missingFewer} fewer missing` : d.missingFewer < 0 ? `${-d.missingFewer} more missing` : 'the same') : ''}</span>
        </button>
      {/each}
    {:else if studio.labSmokeReport?.dryRun}
      <div class="ks-pad">
        <div class="note warn">Rehearse makes no pictures. This is the plan of a live run; switch to Live to play on the test build.</div>
        <pre class="ks-code">{studio.labSmokeReport.plannedCommands.join('\n')}</pre>
      </div>
    {:else}
      <div class="ks-pad">
        <div class="ks-empty">
          <span class="h2">Play the kit on each screen shape</span>
          <span class="note">Each pass sets the shape through the control door, plays on a copy of the save and brings back a screenshot, the frame rate, missing shaders and the log. {live ? '' : 'Rehearse only plans the commands; switch to Live for pictures.'}</span>
        </div>
      </div>
    {/if}
  </section>

  <aside class="ks-insp">
    {#if pass && pass.fpsAvg !== null}
      <InspectorSection title="{pass.aspect} pass">
        <div class="ks-mon">
          <div><div class="v">{pass.fpsAvg.toFixed(1)}</div><div class="meta">avg fps</div></div>
          <div><div class="v">{pass.fpsP1?.toFixed(1) ?? '-'}</div><div class="meta">1% low</div></div>
          <div><div class="v">{pass.missingShaders.length}</div><div class="meta">missing shaders</div></div>
          {#if pass.tempCAvg !== null && pass.tempCAvg !== undefined}
            <div><div class="v">{pass.tempCAvg.toFixed(1)} C</div><div class="meta">avg temp{pass.tempCPeak !== null && pass.tempCPeak !== undefined ? ` (${pass.tempCPeak.toFixed(1)} peak)` : ''}</div></div>
          {/if}
          {#if pass.powerWAvg !== null && pass.powerWAvg !== undefined}
            <div><div class="v">{pass.powerWAvg.toFixed(2)} W</div><div class="meta">avg power</div></div>
          {/if}
          {#if pass.ramPeakMb !== null && pass.ramPeakMb !== undefined}
            <div><div class="v">{pass.ramPeakMb.toFixed(0)} MB</div><div class="meta">ram peak{pass.ramDriftMbPerMin !== null && pass.ramDriftMbPerMin !== undefined ? ` (${pass.ramDriftMbPerMin.toFixed(2)}/m)` : ''}</div></div>
          {/if}
          {#if pass.cpuFrameMs !== null && pass.cpuFrameMs !== undefined || pass.gpuFrameMs !== null && pass.gpuFrameMs !== undefined}
            <div><div class="v">{pass.cpuFrameMs?.toFixed(1) ?? '-'} / {pass.gpuFrameMs?.toFixed(1) ?? '-'}</div><div class="meta">cpu / gpu ms</div></div>
          {/if}
        </div>
      </InspectorSection>
      <InspectorSection title="What the runtime said" meta="log excerpt">
        <div class="ks-log">{#each [...pass.logExcerpt, ...pass.errorLines] as line, i (i)}<div class={logClass(line)}>{line}</div>{:else}<span class="meta">Nothing logged.</span>{/each}</div>
      </InspectorSection>
    {/if}

    <InspectorSection title="Target">
      {#if studio.labAdb && !studio.labAdb.found}
        <span class="note">adb is not installed. Install it here; Mistel keeps its own copy.</span>
        <div class="ks-line"><Button variant="pri" disabled={device.busy === 'install-adb'} onclick={() => void device.installAdb().then(() => studio.discoverLab(device.adb))}>{device.busy === 'install-adb' ? 'Installing' : 'Install adb'}</Button></div>
      {/if}
      <div class="ks-box">
        {#each studio.labTargets as t (t.id)}
          <button type="button" class="ks-bl tgt" class:on={t.id === studio.labSelectedTargetId} style="grid-template-columns:minmax(0,1fr) auto" disabled={!t.usable} onclick={() => void studio.selectLabTarget(t.id, device.adb)}>
            <span><span style="font-weight:500">{labTargetLabel(t)}</span><br /><span class="ks-hash">{t.target}</span>{#if t.reason}<br /><span class="bad" style="font-size:12px">{t.reason}</span>{/if}</span>
            {#if t.usable}<State fit="ok">{t.id === studio.labSelectedTargetId && studio.labValidation?.checkedOnDevice ? 'Verified on device' : 'Ready'}</State>{:else}<State fit="bad">Never</State>{/if}
          </button>
        {:else}
          <div class="ks-bn">{studio.labDiscovering ? 'Looking for devices' : 'No test or developer build found. Connect the handheld over USB or Wi-Fi.'}</div>
        {/each}
      </div>
      {#if studio.labValidation}<span class="note">{validationHeadline(studio.labValidation)}. Plays on a {studio.labValidation.saveIsolation.envVar} copy; the env file is written before and restored after.</span>{/if}
      <div class="ks-line"><Button class="sm" disabled={studio.labDiscovering} onclick={() => void studio.discoverLab(device.adb)}>{studio.labDiscovering ? 'Looking' : 'Look again'}</Button></div>
    </InspectorSection>

    <InspectorSection title="Prewarm seeds" meta={studio.labPullReport ? `${studio.labPullReport.pulledCount} pulled` : ''}>
      {#if studio.labPullReport}
        {#each studio.labPullReport.files as f (f.name)}<div class="ks-checkline"><span class="ks-mono13" style="flex:1">{f.name}</span><span class="meta">{f.status}</span></div>{/each}
        <span class="note">Seeds are the play module: players get them without a rebuild. Run again to compare.</span>
      {:else}
        <span class="note">After a live run, pull the shaders the game built into seeds/, then run again to see the missing ones go.</span>
      {/if}
    </InspectorSection>

    <InspectorSection title="Add to compat.toml" meta={studio.compatAdded ? 'added' : ''}>
      {#if draft}
        <div class="two">
          <Field label="Device" bind:value={draft.device} />
          <Field label="Game version" mono bind:value={draft.gameVersion} />
          <Field label="GPU" bind:value={() => draft?.gpu ?? '', (v) => draft && (draft.gpu = v)} />
          <Field label="Driver" bind:value={() => draft?.driver ?? '', (v) => draft && (draft.driver = v)} />
        </div>
        <pre class="ks-code">[[device_reports]]{`\ndevice = "${draft.device}"\ngame_version = "${draft.gameVersion}"\nstatus = "${draft.status}"\nfps_avg = ${draft.fpsAvg?.toFixed(1) ?? '-'}${draft.tempCAvg != null ? `\ntemp_c_avg = ${draft.tempCAvg.toFixed(2)}` : ''}${draft.powerWAvg != null ? `\npower_w_avg = ${draft.powerWAvg.toFixed(2)}` : ''}${draft.ramPeakMb != null ? `\nram_peak_mb = ${draft.ramPeakMb.toFixed(2)}` : ''}${draft.ramDriftMbPerMin != null ? `\nram_drift_mb_per_min = ${draft.ramDriftMbPerMin.toFixed(2)}` : ''}\nscreen_shape = "${draft.screenShape}"`}</pre>
        <div class="ks-line"><Button variant="pri" disabled={studio.compatBusy} onclick={addReport}>Add this report</Button><Button onclick={() => (draft = null)}>Not now</Button></div>
      {:else}
        <span class="note">A device report from the selected live pass. You check it before it is written; compat.toml must stay valid.</span>
        <div class="ks-line"><Button disabled={!pass || pass.fpsAvg === null} onclick={proposeReport}>Propose a report</Button></div>
      {/if}
    </InspectorSection>
  </aside>
</div>

<style>
  .two { display: grid; grid-template-columns: 1fr 1fr; gap: 8px; }
  .tgt { width: 100%; border: 0; border-bottom: 1px solid var(--rule); background: none; text-align: left; cursor: pointer; }
  .tgt.on { background: var(--sel); }
  .tgt:disabled { cursor: not-allowed; }
  .bad { color: var(--bad); }
  .warn { color: var(--warn); }
</style>
