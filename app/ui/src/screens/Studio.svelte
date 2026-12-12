<script lang="ts">
  import { onMount } from 'svelte';
  import Button from '../components/Button.svelte';
  import Checkbox from '../components/Checkbox.svelte';
  import Field from '../components/Field.svelte';
  import Icon from '../components/Icon.svelte';
  import PageHeader from '../components/PageHeader.svelte';
  import Segment from '../components/Segment.svelte';
  import Select from '../components/Select.svelte';
  import Tag from '../components/Tag.svelte';
  import { inTauri } from '$lib/status.svelte';
  import { device } from '$lib/device/store.svelte';
  import { toasts } from '$lib/toasts.svelte';
  import { workspace } from '$lib/workspace.svelte';
  import {
    ASPECT_PRESETS,
    COMMON_FEATURE_FLAGS,
    RECIPE_LAYERS,
    SMOKE_ASPECT_PRESETS,
    conflictSummary,
    exportableTargets,
    extractExportModules,
    extractVerifyDetails,
    filterEntries,
    formatArtifactKind,
    formatBytes,
    impactLabel,
    inferRecipeKind,
    labTargetLabel,
    labTargetTone,
    signatureBadge,
    targetDisplayLabel,
    trustBadge,
  } from '$lib/studio/model';
  import { studio } from '$lib/studio/store.svelte';
  import type { OperationMode, StudioSubView } from '$lib/studio/types';

  const SUB_VIEWS: { value: StudioSubView; label: string }[] = [
    { value: 'init', label: 'Init' },
    { value: 'content', label: 'Content & Display' },
    { value: 'lab', label: 'Device Lab' },
    { value: 'export', label: 'Export & Diff' },
    { value: 'verify', label: 'Verify' },
  ];

  const INIT_TARGETS: { id: string; label: string }[] = [
    { id: 'peanuts', label: 'Peanuts Native (.pnk)' },
    { id: 'mnmf', label: 'Mistel Mod (.mnmf)' },
  ];

  const MODE_OPTIONS: { value: OperationMode; label: string }[] = [
    { value: 'handheld', label: 'Handheld (720p base)' },
    { value: 'docked', label: 'Docked (1080p base)' },
  ];

  const exportTargets = $derived(exportableTargets(studio.targets));
  const targetOptions = $derived(
    exportTargets.map((t) => ({ value: t.id, label: targetDisplayLabel(t) })),
  );
  const selectedTargetInfo = $derived(
    exportTargets.find((t) => t.id === studio.exportTarget) ?? exportTargets[0] ?? null,
  );

  const verifyDetails = $derived(
    studio.verifyReport ? extractVerifyDetails(studio.verifyReport) : null,
  );
  const verifyTrustBadge = $derived(
    studio.verifyReport ? trustBadge(studio.verifyReport.trustTier) : null,
  );
  const verifySigBadge = $derived(
    verifyDetails?.signature ? signatureBadge(verifyDetails.signature.status) : null,
  );
  const capabilityEntries = $derived(
    studio.verifyReport ? Object.entries(studio.verifyReport.capabilities) : [],
  );

  const exportModules = $derived(
    studio.exportReport ? extractExportModules(studio.exportReport) : [],
  );
  const diffImpact = $derived(
    studio.diffReport ? impactLabel(studio.diffReport.impact) : null,
  );

  const contentConflict = $derived(
    studio.contentMergeReport ? conflictSummary(studio.contentMergeReport) : null,
  );
  const contentEntryCount = $derived(
    studio.contentListReport ? Object.keys(studio.contentListReport.entries).length : 0,
  );
  const filteredContentRows = $derived(
    studio.contentListReport
      ? filterEntries(studio.contentListReport.entries, studio.contentEdits, studio.contentSearch)
      : [],
  );
  const editableKind = $derived(
    studio.contentListReport ? inferRecipeKind(studio.contentListReport.format) : null,
  );
  const recipePreview = $derived(studio.recipePreview);
  const bothDisplayLayoutsSet = $derived(
    Boolean(studio.panesJsonPath.trim() && studio.displayBlytPath.trim()),
  );

  const selectedLabTarget = $derived(
    studio.labTargets.find((t) => t.id === studio.labSelectedTargetId) ?? null,
  );
  const selectedLabTone = $derived(
    selectedLabTarget ? labTargetTone(selectedLabTarget) : 'mute',
  );

  let recipeOutputPath = $state('');

  onMount(() => {
    void studio.loadTargets();
  });

  $effect(() => {
    if (studio.subView === 'lab' && !studio.labAdb && !studio.labDiscovering) {
      void studio.discoverLab(device.adb);
    }
  });

  async function pickDialog() {
    if (!inTauri) {
      toasts.show('File pickers need the Mistel window; type a path to test without Tauri.', 'warn');
      return null;
    }
    return import('@tauri-apps/plugin-dialog');
  }

  async function pickArtifact() {
    const d = await pickDialog();
    const picked = await d?.open({
      multiple: false,
      title: 'Select an artifact to verify',
      filters: [{ name: 'Mistel artifacts', extensions: ['pnk', 'mnmf', 'mncf'] }],
    });
    if (typeof picked === 'string') studio.verifyPath = picked;
  }

  async function pickVerifyDump() {
    const d = await pickDialog();
    const picked = await d?.open({
      directory: true,
      multiple: false,
      title: 'Select a local Switch dump folder',
    });
    if (typeof picked === 'string') studio.verifyDump = picked;
  }

  async function pickVerifyTrust() {
    const d = await pickDialog();
    const picked = await d?.open({
      multiple: false,
      title: 'Select a trust list or public key file',
      filters: [{ name: 'Keys and trust lists', extensions: ['toml', 'pub'] }],
    });
    if (typeof picked === 'string') studio.verifyTrust = picked;
  }

  async function pickProjectDir() {
    const d = await pickDialog();
    const picked = await d?.open({
      directory: true,
      multiple: false,
      title: 'Select a project folder (mistel.toml or kit.toml)',
    });
    if (typeof picked === 'string') studio.projectDir = picked;
  }

  async function pickExportOutput() {
    const d = await pickDialog();
    const ext = selectedTargetInfo?.extension ?? 'pnk';
    const picked = await d?.save({
      title: `Save unsigned .${ext} archive`,
      defaultPath: `project.${ext}`,
      filters: [{ name: selectedTargetInfo?.name ?? 'Target archive', extensions: [ext] }],
    });
    if (typeof picked === 'string') studio.exportOutput = picked;
  }

  async function pickDiffFile(which: 'old' | 'new') {
    const d = await pickDialog();
    const picked = await d?.open({
      multiple: false,
      title: which === 'old' ? 'Select older .pnk archive' : 'Select newer .pnk archive',
      filters: [{ name: 'Peanuts Native Kit', extensions: ['pnk'] }],
    });
    if (typeof picked === 'string') {
      if (which === 'old') studio.diffOldPath = picked;
      else studio.diffNewPath = picked;
    }
  }

  async function pickContentTarget() {
    const d = await pickDialog();
    const picked = await d?.open({
      multiple: false,
      title: 'Select a local dump content file',
      filters: [{ name: 'Content files', extensions: ['msbt', 'byml', 'bgyml', 'sarc', 'szs', 'json', 'ini', 'cfg'] }],
    });
    if (typeof picked === 'string') studio.contentPath = picked;
  }

  async function pickRecipeOutput(): Promise<string | null> {
    const d = await pickDialog();
    const baseName = (studio.draftId.trim() || 'content_patch').replace(/[^A-Za-z0-9_-]+/g, '_');
    const picked = await d?.save({
      title: 'Save content recipe (.toml)',
      defaultPath: `${baseName}.toml`,
      filters: [{ name: 'Content recipes', extensions: ['toml'] }],
    });
    if (typeof picked === 'string') {
      recipeOutputPath = picked;
      return picked;
    }
    return null;
  }

  async function handleSaveRecipe() {
    let targetPath = recipeOutputPath.trim();
    if (!targetPath) {
      const picked = await pickRecipeOutput();
      if (!picked) return;
      targetPath = picked;
    }
    await studio.saveContentRecipe(targetPath);
  }

  async function pickContentRecipes() {
    const d = await pickDialog();
    const picked = await d?.open({
      multiple: true,
      title: 'Select content patch recipe files (.toml)',
      filters: [{ name: 'Content recipes', extensions: ['toml'] }],
    });
    if (!picked) return;
    studio.addRecipes(Array.isArray(picked) ? picked : [picked]);
  }

  async function pickContentOutput() {
    const d = await pickDialog();
    const picked = await d?.save({
      title: 'Save merged content overlay',
    });
    if (typeof picked === 'string') studio.contentOutput = picked;
  }

  async function pickScreenToml() {
    const d = await pickDialog();
    const picked = await d?.open({
      multiple: false,
      title: 'Select display/screen.toml',
      filters: [{ name: 'Screen configuration', extensions: ['toml'] }],
    });
    if (typeof picked === 'string') studio.screenTomlPath = picked;
  }

  async function pickPanesJson() {
    const d = await pickDialog();
    const picked = await d?.open({
      multiple: false,
      title: 'Select UI panes layout JSON',
      filters: [{ name: 'JSON layout', extensions: ['json'] }],
    });
    if (typeof picked === 'string') studio.panesJsonPath = picked;
  }

  async function pickBlytLayout() {
    const d = await pickDialog();
    const picked = await d?.open({
      multiple: false,
      title: 'Select a Nintendo .bflyt layout or .szs/.sarc archive',
      filters: [{ name: 'Nintendo layout', extensions: ['bflyt', 'szs', 'sarc'] }],
    });
    if (typeof picked === 'string') studio.displayBlytPath = picked;
  }

  async function pickInitDump() {
    const d = await pickDialog();
    const picked = await d?.open({
      directory: true,
      multiple: false,
      title: 'Select a local Switch game dump folder (with exefs/ or romfs/)',
    });
    if (typeof picked === 'string') studio.initDumpDir = picked;
  }

  async function pickInitProjectDir() {
    const d = await pickDialog();
    const picked = await d?.open({
      directory: true,
      multiple: false,
      title: 'Select destination folder for mistel.toml project',
    });
    if (typeof picked === 'string') studio.initProjectDir = picked;
  }

  async function pickLabArtifact() {
    const d = await pickDialog();
    const picked = await d?.open({
      multiple: false,
      title: 'Select a .pnk, .mnmf, or .mncf artifact to stage',
      filters: [{ name: 'Mistel artifacts', extensions: ['pnk', 'mnmf', 'mncf'] }],
    });
    if (typeof picked === 'string') studio.labArtifactPath = picked;
  }

  async function pickLabSmokeOut() {
    const d = await pickDialog();
    const picked = await d?.open({
      directory: true,
      multiple: false,
      title: 'Select folder for smoke logs and screenshots (optional)',
    });
    if (typeof picked === 'string') studio.labSmokeOutDir = picked;
  }

  async function pickLabSeedsOut() {
    const d = await pickDialog();
    const picked = await d?.open({
      directory: true,
      multiple: false,
      title: 'Select output folder for prewarm .seed files',
    });
    if (typeof picked === 'string') studio.labSeedsOut = picked;
  }

  function formatRect(r: { x: number; y: number; w: number; h: number }): string {
    return `${Math.round(r.x)}, ${Math.round(r.y)} (${Math.round(r.w)} x ${Math.round(r.h)})`;
  }
</script>

<PageHeader
  title="Studio"
  sub="Verify artifacts, export universal projects, merge content recipes, and plan screen layouts"
>
  <Segment options={SUB_VIEWS} bind:value={studio.subView} label="Studio sections" />
</PageHeader>

{#if studio.subView === 'init'}
  <div class="split">
    <aside class="panel">
      <div class="sect">
        <span class="h3">1. Switch dump</span>
        <span class="note">Inspect a local game dump (exefs/ and romfs/) to read its Title ID, NSO Build ID, and engine layout.</span>
        <div class="pickrow">
          <Field label="Local dump folder" mono placeholder="path/to/0100000000ABC000" bind:value={studio.initDumpDir} />
          <Button onclick={() => void pickInitDump()}>Browse</Button>
        </div>
        <div class="btns">
          <Button disabled={studio.dumpBusy} onclick={() => void studio.inspectDump()}>
            {studio.dumpBusy ? 'Inspecting...' : 'Inspect dump'}
          </Button>
        </div>
        {#if studio.dumpError}<p class="msg badbox">{studio.dumpError}</p>{/if}
      </div>

      <div class="sect last">
        <span class="h3">2. Initialize Mistel project</span>
        <span class="note">Create a universal mistel.toml project folder (targets .pnk, .mnmf) without storing any game files.</span>
        <div class="pickrow">
          <Field label="Project output folder" mono placeholder="path/to/my-kit" bind:value={studio.initProjectDir} />
          <Button onclick={() => void pickInitProjectDir()}>Browse</Button>
        </div>
        <Field label="Project name (optional)" placeholder="Auto-detected or custom name" bind:value={studio.initName} />

        <div class="sect-tight">
          <span class="lbl">Enabled target formats</span>
          <div class="presets">
            {#each INIT_TARGETS as t (t.id)}
              <button
                type="button"
                class="preset"
                class:on={studio.initTargets.includes(t.id)}
                onclick={() => studio.toggleInitTarget(t.id)}
              >
                {t.label}
              </button>
            {/each}
          </div>
        </div>

        <Checkbox bind:checked={studio.initForce}>
          <span>Overwrite existing files in destination folder</span>
        </Checkbox>

        <Button variant="pri" disabled={studio.initBusy} onclick={() => void studio.initProject()}>
          {studio.initBusy ? 'Initializing...' : 'Initialize project'}
        </Button>
        {#if studio.initError}<p class="msg badbox">{studio.initError}</p>{/if}
      </div>
    </aside>

    <section class="canvas">
      {#if studio.initReport}
        {@const ir = studio.initReport}
        <div class="headband">
          <div class="titleline">
            <span class="h2">Project initialized</span>
            <Tag mono>{ir.titleId}</Tag>
            {#each ir.targets as tg (tg)}<Tag mono>{tg}</Tag>{/each}
            <span class="st ok push"><i class="sq ok"></i>Ready</span>
          </div>
          <span class="meta mono">{ir.manifestPath}</span>
          <div class="btns">
            <Button variant="pri" onclick={() => (studio.subView = 'content')}>Edit Content &amp; Display</Button>
            <Button onclick={() => (studio.subView = 'export')}>Export .pnk / .mnmf</Button>
            <Button onclick={() => (studio.subView = 'lab')}>Open Device Lab</Button>
          </div>
        </div>

        <div class="sect">
          <dl class="kv">
            <dt>Project folder</dt><dd class="mono">{ir.projectDir}</dd>
            <dt>Builds detected</dt><dd class="mono">{ir.builds.join(', ') || 'none'}</dd>
            <dt>Created files</dt><dd>{ir.createdFiles.length}</dd>
          </dl>
          {#if ir.warnings.length}
            {#each ir.warnings as w, i (i)}<div class="msg warnbox">{w}</div>{/each}
          {/if}
          {#if ir.createdFiles.length}
            <div class="tblwrap">
              <table class="tbl">
                <thead><tr><th>Scaffolded file</th></tr></thead>
                <tbody>
                  {#each ir.createdFiles as cf (cf)}
                    <tr><td class="mono">{cf}</td></tr>
                  {/each}
                </tbody>
              </table>
            </div>
          {/if}
        </div>
      {/if}

      {#if studio.dumpReport}
        {@const dr = studio.dumpReport}
        <div class="headband">
          <div class="titleline">
            <span class="h2">Dump inspection</span>
            <Tag mono>{dr.titleId ?? 'unknown title ID'}</Tag>
            {#if dr.romfs.engineHint}<Tag mono>{dr.romfs.engineHint}</Tag>{/if}
          </div>
          <span class="meta mono">{dr.path}</span>
        </div>

        <div class="sect">
          <dl class="kv">
            <dt>ExeFS present</dt><dd>{dr.exefsPresent ? 'Yes' : 'No'}</dd>
            <dt>Main NSO build (16B)</dt><dd class="mono">{dr.mainBuildId16 ?? 'none'}</dd>
            <dt>RomFS files / dirs</dt><dd>{dr.romfs.present ? `${dr.romfs.fileCount} files / ${dr.romfs.dirCount} dirs (${formatBytes(dr.romfs.totalBytes)})` : 'Not found'}</dd>
            <dt>Detected markers</dt><dd class="mono">{dr.romfs.markers.join(', ') || 'none'}</dd>
          </dl>
          {#if dr.warnings.length}
            {#each dr.warnings as w, i (i)}<div class="msg warnbox">{w}</div>{/each}
          {/if}
          {#if dr.modules.length}
            <div class="tblwrap">
              <table class="tbl">
                <thead>
                  <tr><th>Module</th><th>Size</th><th>NSO / Header</th><th>Build ID (16B)</th><th>Issues</th></tr>
                </thead>
                <tbody>
                  {#each dr.modules as m (m.name)}
                    <tr>
                      <td class="mono">{m.name}</td>
                      <td>{formatBytes(m.size)}</td>
                      <td class="mono">{m.isNso ? (m.headerValid ? 'NSO0 ok' : 'NSO0 invalid') : 'raw'}</td>
                      <td class="mono hash">{m.buildId16 ?? '-'}</td>
                      <td>{m.issues.join('; ') || '-'}</td>
                    </tr>
                  {/each}
                </tbody>
              </table>
            </div>
          {/if}
        </div>
      {/if}

      {#if !studio.dumpReport && !studio.initReport}
        <div class="empty">
          <span class="h2">Start a universal kit or mod project</span>
          <span class="note">Select a local Switch game dump and an output directory on the left to inspect builds and scaffold mistel.toml, compat.toml, display/screen.toml, and content recipes without running any CLI commands.</span>
        </div>
      {/if}
    </section>
  </div>
{:else if studio.subView === 'lab'}
  <div class="split">
    <aside class="panel">
      <div class="sect">
        <div class="subhead">
          <span class="h3">ADB &amp; target discovery</span>
          <Button disabled={studio.labDiscovering} onclick={() => void studio.discoverLab(device.adb)}>
            {studio.labDiscovering ? 'Scanning...' : 'Refresh'}
          </Button>
        </div>

        {#if studio.labAdb}
          <div class="box">
            <div class="titleline">
              <span class="st {studio.labAdb.found ? 'ok' : 'warn'}">
                <i class="sq {studio.labAdb.found ? 'ok' : 'warn'}"></i>
                {studio.labAdb.found
                  ? studio.labAdb.managed
                    ? 'Managed ADB (platform-tools)'
                    : 'System ADB'
                  : 'ADB not found'}
              </span>
              {#if !studio.labAdb.found}
                <Button onclick={() => workspace.go('settings')}>Open Settings</Button>
              {/if}
            </div>
            {#if studio.labAdb.path}
              <span class="meta mono hash">{studio.labAdb.path}</span>
            {:else if studio.labAdb.looked.length}
              <span class="note">Checked: {studio.labAdb.looked.join(', ')}. Install ADB in Settings -&gt; Devices.</span>
            {/if}
          </div>
        {/if}

        {#if studio.labError}<p class="msg badbox">{studio.labError}</p>{/if}

        {#if studio.labTargets.length}
          <div class="targetlist">
            {#each studio.labTargets as t (t.id)}
              <button
                type="button"
                class="targetcard"
                class:sel={studio.labSelectedTargetId === t.id}
                onclick={() => void studio.selectLabTarget(t.id, device.adb)}
              >
                <div class="titleline">
                  <span class="h3">{labTargetLabel(t)}</span>
                  <span class="st push {labTargetTone(t)}">
                    <i class="sq {labTargetTone(t)}"></i>{t.usable ? 'Ready' : 'Blocked'}
                  </span>
                </div>
                <span class="meta mono">{t.id}</span>
                <span class="meta">Isolation: <span class="mono">{t.saveIsolation.envVar}</span> ({t.saveIsolation.strategy})</span>
                {#if t.reason}<span class="meta bad">{t.reason}</span>{/if}
              </button>
            {/each}
          </div>
        {:else if !studio.labDiscovering}
          <span class="note">No Android test builds or desktop test targets discovered yet. Connect your handheld over USB/Wi-Fi or configure Settings -&gt; Devices.</span>
        {/if}

        {#if studio.labDiagnostics.length}
          <ul class="plainlist">
            {#each studio.labDiagnostics as diag, i (i)}
              <li class="msg warnbox mono">{diag}</li>
            {/each}
          </ul>
        {/if}
      </div>

      <div class="sect last">
        <div class="subhead">
          <span class="h3">Target verification</span>
          <Button
            disabled={studio.labValidating || !studio.labSelectedTargetId}
            onclick={() => void studio.validateLabTarget(device.adb)}
          >
            {studio.labValidating ? 'Checking...' : 'Verify target'}
          </Button>
        </div>

        {#if studio.labValidation}
          {@const v = studio.labValidation}
          <div class="msg {v.allowed ? 'okbox' : 'badbox'}">
            <div><strong>{v.allowed ? 'Target allowed (Test/Dev build verified)' : 'Target refused'}</strong></div>
            <div class="mono">{v.targetId}</div>
            <div>Save isolation: <span class="mono">{v.saveIsolation.envVar}</span> -> <span class="mono">{v.saveIsolation.savePathHint ?? v.saveIsolation.strategy}</span></div>
            <div class="note">{v.note}</div>
          </div>
        {:else if studio.labValidationError}
          <p class="msg badbox">{studio.labValidationError}</p>
        {:else}
          <span class="note">Select a target above to confirm release-guard and DM_SAVE isolation before pushing or running smoke tests.</span>
        {/if}
      </div>
    </aside>

    <section class="canvas">
      <div class="headband">
        <div class="titleline">
          <span class="h2">Device Lab</span>
          {#if selectedLabTarget}
            <Tag mono>{selectedLabTarget.target}</Tag>
            <span class="st {selectedLabTone}"><i class="sq {selectedLabTone}"></i>{selectedLabTarget.label}</span>
          {:else}
            <Tag>No target selected</Tag>
          {/if}
        </div>
        <span class="note">Push .pnk / .mnmf / .mncf builds to test/dev packages only, run DM_SAVE-isolated smoke passes across screen aspects, and pull compiled .seed caches.</span>
      </div>

      <div class="sect">
        <span class="h3">1. Stage or push artifact</span>
        <div class="pickrow">
          <Field label="Artifact file (.pnk, .mnmf, .mncf)" mono placeholder="sample-v1.pnk" bind:value={studio.labArtifactPath} />
          <Button onclick={() => void pickLabArtifact()}>Browse</Button>
          {#if studio.exportReport?.written}
            <Button onclick={() => (studio.labArtifactPath = studio.exportReport?.outputPath ?? '')}>
              Use last export
            </Button>
          {/if}
        </div>
        <div class="btns">
          <Checkbox bind:checked={studio.labPushDryRun}>
            <span>Dry run (plan push without modifying device)</span>
          </Checkbox>
          <Button
            variant="pri"
            disabled={studio.labPushing || !studio.labSelectedTargetId}
            onclick={() => void studio.pushLabArtifact(device.adb)}
          >
            {studio.labPushing ? 'Working...' : studio.labPushDryRun ? 'Plan push' : 'Push to device'}
          </Button>
        </div>
        {#if studio.labPushError}<p class="msg badbox">{studio.labPushError}</p>{/if}
        {#if studio.labPushReport}
          {@const pr = studio.labPushReport}
          <div class="box">
            <div class="titleline">
              <Tag mono>.{pr.artifactKind}</Tag>
              <span class="st ok"><i class="sq ok"></i>{pr.pushed ? 'Staged on device' : 'Dry run ok'}</span>
              <span class="meta">{formatBytes(pr.bytes)}</span>
            </div>
            <dl class="kv">
              <dt>Destination</dt><dd class="mono">{pr.destination}</dd>
              <dt>Save isolation</dt><dd class="mono">{pr.saveIsolation.envVar} ({pr.saveIsolation.strategy})</dd>
              <dt>SHA-256</dt><dd class="mono hash">{pr.sha256}</dd>
            </dl>
            <span class="note">{pr.note}</span>
          </div>
        {/if}
      </div>

      <div class="sect">
        <span class="h3">2. Save-isolated smoke run (DM_SAVE copy)</span>
        <div class="two">
          <Field label="Title ID (16 hex)" mono placeholder="0100000000ABC000" bind:value={studio.labTitleId} />
          <Field label="Seconds per aspect (5-120)" mono placeholder="20" bind:value={studio.labSmokeSeconds} />
        </div>
        <div class="sect-tight">
          <span class="lbl">Aspect passes ({studio.labSmokeAspects.length} selected)</span>
          <div class="presets">
            {#each SMOKE_ASPECT_PRESETS as asp (asp)}
              <button
                type="button"
                class="preset"
                class:on={studio.labSmokeAspects.includes(asp)}
                onclick={() => studio.toggleSmokeAspect(asp)}
              >
                {asp}
              </button>
            {/each}
          </div>
        </div>
        <div class="pickrow">
          <Field label="Logs &amp; screenshots output folder (optional)" mono placeholder="smoke-out" bind:value={studio.labSmokeOutDir} />
          <Button onclick={() => void pickLabSmokeOut()}>Browse</Button>
          {#if studio.labSmokeOutDir}<Button onclick={() => (studio.labSmokeOutDir = '')}>Clear</Button>{/if}
        </div>
        <div class="btns">
          <Checkbox bind:checked={studio.labSmokeDryRun}>
            <span>Dry run (preview isolated ADB / runtime commands)</span>
          </Checkbox>
          <Button
            variant="pri"
            disabled={studio.labSmoking || !studio.labSelectedTargetId}
            onclick={() => void studio.runLabSmoke(device.adb)}
          >
            {studio.labSmoking ? 'Running...' : studio.labSmokeDryRun ? 'Plan smoke' : 'Run smoke'}
          </Button>
        </div>
        {#if studio.labSmokeError}<p class="msg badbox">{studio.labSmokeError}</p>{/if}
        {#if studio.labSmokeReport}
          {@const sr = studio.labSmokeReport}
          <div class="box">
            <div class="titleline">
              <Tag mono>{sr.titleId}</Tag>
              <span class="st {sr.ok ? 'ok' : 'bad'}"><i class="sq {sr.ok ? 'ok' : 'bad'}"></i>{sr.dryRun ? 'Dry run plan' : sr.ok ? 'Smoke passed' : 'Smoke issues'}</span>
              <span class="st {sr.saveIsolated ? 'ok' : 'bad'}"><i class="sq {sr.saveIsolated ? 'ok' : 'bad'}"></i>{sr.saveIsolated ? 'Save isolated' : 'Save NOT isolated'}</span>
              <span class="st {sr.envRestored ? 'ok' : 'warn'}"><i class="sq {sr.envRestored ? 'ok' : 'warn'}"></i>{sr.envRestored ? 'Env restored' : 'Env check'}</span>
            </div>

            {#if sr.runs.length}
              <div class="tblwrap">
                <table class="tbl">
                  <thead>
                    <tr><th>Aspect</th><th>Duration</th><th>FPS avg / p1</th><th>Missing shaders</th><th>Errors</th></tr>
                  </thead>
                  <tbody>
                    {#each sr.runs as ar (ar.aspect)}
                      <tr>
                        <td class="mono">{ar.aspect}</td>
                        <td>{ar.durationSecs}s</td>
                        <td class="mono">{ar.fpsAvg !== null ? ar.fpsAvg.toFixed(1) : '-'} / {ar.fpsP1 !== null ? ar.fpsP1.toFixed(1) : '-'}</td>
                        <td>{ar.missingShaders.length}</td>
                        <td>{ar.errorLines.length}</td>
                      </tr>
                    {/each}
                  </tbody>
                </table>
              </div>
            {/if}

            {#if sr.plannedCommands.length}
              <pre class="tomlpreview mono">{sr.plannedCommands.join('\n')}</pre>
            {/if}
            {#if sr.warnings.length}
              {#each sr.warnings as sw, i (i)}<div class="msg warnbox">{sw}</div>{/each}
            {/if}
          </div>
        {/if}
      </div>

      <div class="sect last">
        <span class="h3">3. Pull prewarm shader seeds</span>
        <div class="pickrow">
          <Field label="Output folder for .seed files" mono placeholder="demo-project/seeds" bind:value={studio.labSeedsOut} />
          <Button onclick={() => void pickLabSeedsOut()}>Browse</Button>
        </div>
        <div class="btns">
          <Checkbox bind:checked={studio.labPullDryRun}>
            <span>Dry run (list seeds without copying)</span>
          </Checkbox>
          <Button
            disabled={studio.labPulling || !studio.labSelectedTargetId}
            onclick={() => void studio.pullLabSeeds(device.adb)}
          >
            {studio.labPulling ? 'Pulling...' : studio.labPullDryRun ? 'Plan seed pull' : 'Pull seeds'}
          </Button>
        </div>
        {#if studio.labPullError}<p class="msg badbox">{studio.labPullError}</p>{/if}
        {#if studio.labPullReport}
          {@const pl = studio.labPullReport}
          <div class="box">
            <div class="titleline">
              <Tag mono>{pl.titleId}</Tag>
              <span class="st ok"><i class="sq ok"></i>{pl.dryRun ? 'Dry run plan' : `Pulled ${pl.pulledCount} (${pl.skippedCount} unchanged)`}</span>
            </div>
            <span class="note">{pl.note}</span>
            {#if pl.files.length}
              <div class="tblwrap">
                <table class="tbl">
                  <thead><tr><th>File</th><th>Status</th><th>Size</th><th>Local path</th></tr></thead>
                  <tbody>
                    {#each pl.files as pf (pf.name)}
                      <tr>
                        <td class="mono">{pf.name}</td>
                        <td class="mono">{pf.status}</td>
                        <td>{formatBytes(pf.bytes)}</td>
                        <td class="mono hash">{pf.localPath}</td>
                      </tr>
                    {/each}
                  </tbody>
                </table>
              </div>
            {/if}
          </div>
        {/if}
      </div>
    </section>
  </div>
{:else if studio.subView === 'verify'}
  <div class="split">
    <aside class="panel">
      <div class="sect">
        <span class="h3">Artifact verification</span>
        <span class="note">Inspect any .pnk, .mnmf, or .mncf file against an optional local dump and trust list.</span>
        <div class="pickrow">
          <Field label="Artifact file" mono placeholder="path/to/artifact.mnmf" bind:value={studio.verifyPath} />
          <Button onclick={() => void pickArtifact()}>Browse</Button>
        </div>
        <div class="pickrow">
          <Field label="Local dump folder (optional)" mono placeholder="path/to/dump" bind:value={studio.verifyDump} />
          <Button onclick={() => void pickVerifyDump()}>Browse</Button>
          {#if studio.verifyDump}<Button onclick={() => (studio.verifyDump = '')}>Clear</Button>{/if}
        </div>
        <div class="pickrow">
          <Field label="Trust list or .pub key (optional)" mono placeholder="trusted.toml or author.pub" bind:value={studio.verifyTrust} />
          <Button onclick={() => void pickVerifyTrust()}>Browse</Button>
          {#if studio.verifyTrust}<Button onclick={() => (studio.verifyTrust = '')}>Clear</Button>{/if}
        </div>
        <Button variant="pri" disabled={studio.verifying} onclick={() => void studio.verify()}>
          {studio.verifying ? 'Verifying...' : 'Verify artifact'}
        </Button>
        {#if studio.verifyError}<p class="msg badbox">{studio.verifyError}</p>{/if}
      </div>
    </aside>

    <section class="canvas">
      {#if studio.verifyReport && verifyDetails && verifyTrustBadge}
        {@const r = studio.verifyReport}
        <div class="headband">
          <div class="titleline">
            <span class="h2">{r.identity.name ?? r.identity.id ?? 'Verified artifact'}</span>
            <Tag mono>{formatArtifactKind(r.artifactKind)}</Tag>
            <Tag mono>{r.targetId}</Tag>
            <span class="st {verifyTrustBadge.tone}"><i class="sq {verifyTrustBadge.tone}"></i>{verifyTrustBadge.label}</span>
            {#if verifySigBadge}
              <span class="st {verifySigBadge.tone}"><i class="sq {verifySigBadge.tone}"></i>{verifySigBadge.label}</span>
            {/if}
            <span class="st push {r.ok ? 'ok' : 'bad'}">
              <i class="sq {r.ok ? 'ok' : 'bad'}"></i>{r.ok ? 'Valid' : 'Validation failed'}
            </span>
          </div>
          {#if r.identity.summary}<span class="note">{r.identity.summary}</span>{/if}
        </div>

        {#if r.errors.length}
          <div class="sect">
            <span class="h3 bad">Errors ({r.errors.length})</span>
            <ul class="plainlist">
              {#each r.errors as err, i (i)}<li class="msg badbox mono">{err}</li>{/each}
            </ul>
          </div>
        {/if}

        {#if r.warnings.length}
          <div class="sect">
            <span class="h3 warn">Warnings ({r.warnings.length})</span>
            <ul class="plainlist">
              {#each r.warnings as warn, i (i)}<li class="msg warnbox">{warn}</li>{/each}
            </ul>
          </div>
        {/if}

        <div class="grid2">
          <div class="sect">
            <span class="h3">Identity</span>
            <dl class="kv">
              <dt>Format</dt><dd class="mono">{r.identity.format ?? 'unknown'}</dd>
              <dt>Id</dt><dd class="mono">{r.identity.id ?? 'none'}</dd>
              <dt>Title ID</dt><dd class="mono">{r.identity.titleId ?? 'none'}</dd>
              <dt>Version</dt><dd class="mono">{r.identity.version ?? 'none'}</dd>
              <dt>Authors</dt><dd>{r.identity.authors.length ? r.identity.authors.join(', ') : 'none'}</dd>
              <dt>License</dt><dd>{r.identity.license ?? 'none'}</dd>
              {#if verifyDetails.gamePlatform || verifyDetails.gameEngine}
                <dt>Platform / Engine</dt>
                <dd class="mono">{[verifyDetails.gamePlatform, verifyDetails.gameEngine].filter(Boolean).join(' / ')}</dd>
              {/if}
              {#if verifyDetails.kinds.length}
                <dt>Mod kinds</dt><dd class="mono">{verifyDetails.kinds.join(', ')}</dd>
              {/if}
              {#if verifyDetails.signature && verifyDetails.signature.signers.length}
                <dt>Signers</dt><dd>{verifyDetails.signature.signers.join(', ')}</dd>
              {/if}
            </dl>
          </div>

          <div class="sect">
            <span class="h3">Declared capabilities</span>
            {#if capabilityEntries.length}
              <div class="tags">
                {#each capabilityEntries as [cap, enabled] (cap)}
                  <span class="cap {enabled ? 'on' : 'off'}">
                    <i class="sq {enabled ? 'ok' : 'off'}"></i>
                    <span class="mono">{cap}</span>
                  </span>
                {/each}
              </div>
            {:else}
              <span class="note">No explicit capability table declared in this artifact.</span>
            {/if}

            {#if verifyDetails.compat?.present}
              <span class="h3 subhead">Compatibility</span>
              <dl class="kv">
                <dt>Status</dt><dd class="mono">{verifyDetails.compat.status ?? 'unknown'}</dd>
                <dt>Confidence</dt><dd class="mono">{verifyDetails.compat.confidence ?? 'unknown'}</dd>
                <dt>Recommended</dt><dd class="mono">{verifyDetails.compat.recommendedVersion ?? 'none'}</dd>
                <dt>Tested versions</dt><dd class="mono">{verifyDetails.compat.testedVersions.join(', ') || 'none'}</dd>
                <dt>Device reports / Issues</dt><dd>{verifyDetails.compat.deviceReportCount} / {verifyDetails.compat.knownIssueCount}</dd>
              </dl>
              {#if verifyDetails.compat.summary}<span class="note">{verifyDetails.compat.summary}</span>{/if}
            {/if}
          </div>
        </div>

        {#if verifyDetails.dumpMatch || verifyDetails.buildResolution}
          <div class="sect">
            <span class="h3">Dump and build resolution</span>
            <dl class="kv">
              {#if verifyDetails.dumpMatch}
                <dt>Dump Title ID</dt>
                <dd class="mono">
                  {verifyDetails.dumpMatch.dumpTitleId ?? 'not found'}
                  {#if verifyDetails.dumpMatch.titleIdMatches !== null}
                    ({verifyDetails.dumpMatch.titleIdMatches ? 'matches' : 'mismatch'})
                  {/if}
                </dd>
                <dt>Dump main build</dt><dd class="mono">{verifyDetails.dumpMatch.dumpMainBuildId ?? 'none'}</dd>
                {#if verifyDetails.dumpMatch.matchedBuildVersion}
                  <dt>Matched version</dt><dd class="mono">{verifyDetails.dumpMatch.matchedBuildVersion}</dd>
                {/if}
              {/if}
              {#if verifyDetails.buildResolution}
                <dt>Build match</dt>
                <dd class="mono">
                  {verifyDetails.buildResolution.version ?? 'unlisted'} ({verifyDetails.buildResolution.matchKind}, {verifyDetails.buildResolution.status})
                </dd>
                <dt>Shader mode</dt><dd class="mono">{verifyDetails.buildResolution.shaderMode}</dd>
              {/if}
            </dl>
          </div>
        {/if}

        {#if verifyDetails.modules.length}
          <div class="sect">
            <span class="h3">Module hashes ({verifyDetails.modules.length})</span>
            <div class="tblwrap">
              <table class="tbl">
                <thead>
                  <tr><th>Module</th><th>Impact</th><th>Files</th><th>Status</th><th>Computed SHA-256</th></tr>
                </thead>
                <tbody>
                  {#each verifyDetails.modules as m (m.name)}
                    <tr>
                      <td class="mono">{m.name}</td>
                      <td class="mono">{m.impact ?? '-'}</td>
                      <td>{m.fileCount}</td>
                      <td><span class="st {m.status === 'ok' ? 'ok' : 'bad'}">{m.status}</span></td>
                      <td class="mono hash">{m.computedSha256 ?? m.declaredSha256 ?? '-'}</td>
                    </tr>
                  {/each}
                </tbody>
              </table>
            </div>
          </div>
        {/if}

        {#if verifyDetails.files.length}
          <div class="sect">
            <span class="h3">Manifested files ({verifyDetails.files.length})</span>
            <div class="tblwrap">
              <table class="tbl">
                <thead>
                  <tr><th>Path</th><th>Expect</th><th>Status</th><th>SHA-256</th></tr>
                </thead>
                <tbody>
                  {#each verifyDetails.files as f (f.path)}
                    <tr>
                      <td class="mono">{f.path}</td>
                      <td class="mono">{f.expect}</td>
                      <td><span class="st {f.status === 'ok' ? 'ok' : 'bad'}">{f.status}</span></td>
                      <td class="mono hash">{f.sha256}</td>
                    </tr>
                  {/each}
                </tbody>
              </table>
            </div>
          </div>
        {/if}
      {:else}
        <div class="empty">
          <span class="h2">No artifact inspected yet</span>
          <span class="note">Select any .pnk, .mnmf, or .mncf file on the left to inspect its signature, trust tier, capabilities, and hashes.</span>
        </div>
      {/if}
    </section>
  </div>
{:else if studio.subView === 'export'}
  <div class="split">
    <aside class="panel">
      <div class="sect">
        <span class="h3">Export universal project</span>
        <span class="note">Build and validate an unsigned artifact from a universal mistel.toml (or legacy kit.toml) project folder.</span>
        <div class="pickrow">
          <Field label="Project folder" mono placeholder="path/to/project" bind:value={studio.projectDir} />
          <Button onclick={() => void pickProjectDir()}>Browse</Button>
        </div>
        {#if targetOptions.length}
          <Select label="Export target" options={targetOptions} bind:value={studio.exportTarget} />
          {#if selectedTargetInfo}
            <span class="note">{selectedTargetInfo.description}</span>
          {/if}
        {:else}
          <span class="note">{studio.targetsError ?? 'Loading registered targets...'}</span>
        {/if}
        <div class="pickrow">
          <Field
            label="Output artifact path"
            mono
            placeholder={selectedTargetInfo ? `out.${selectedTargetInfo.extension}` : 'out.artifact'}
            bind:value={studio.exportOutput}
          />
          <Button onclick={() => void pickExportOutput()}>Save as</Button>
        </div>
        <div class="btns">
          <Button disabled={studio.exporting} onclick={() => void studio.exportProject(true)}>
            Check (Dry Run)
          </Button>
          <Button variant="pri" disabled={studio.exporting} onclick={() => void studio.exportProject(false)}>
            Export Unsigned
          </Button>
        </div>
        {#if studio.exportError}<p class="msg badbox">{studio.exportError}</p>{/if}
      </div>

      <div class="sect last">
        <span class="h3">Compare .pnk archives</span>
        <span class="note">Measure granular update impact (meta, play, content, shaders, code) between two .pnk versions.</span>
        <div class="pickrow">
          <Field label="Older .pnk" mono placeholder="old.pnk" bind:value={studio.diffOldPath} />
          <Button onclick={() => void pickDiffFile('old')}>Browse</Button>
        </div>
        <div class="pickrow">
          <Field label="Newer .pnk" mono placeholder="new.pnk" bind:value={studio.diffNewPath} />
          <Button onclick={() => void pickDiffFile('new')}>Browse</Button>
        </div>
        <Button variant="pri" disabled={studio.diffing} onclick={() => void studio.diff()}>
          {studio.diffing ? 'Comparing...' : 'Compare archives'}
        </Button>
        {#if studio.diffError}<p class="msg badbox">{studio.diffError}</p>{/if}
      </div>
    </aside>

    <section class="canvas">
      {#if studio.exportReport}
        {@const exp = studio.exportReport}
        <div class="headband">
          <div class="titleline">
            <span class="h2">Export result</span>
            <Tag mono>.{exp.extension}</Tag>
            <Tag mono>{exp.projectFormat}</Tag>
            <span class="st {exp.verifyReport.ok ? 'ok' : 'bad'}">
              <i class="sq {exp.verifyReport.ok ? 'ok' : 'bad'}"></i>
              {exp.written ? 'Written unsigned' : 'Dry run valid'}
            </span>
          </div>
          <span class="meta mono">{exp.written ? exp.outputPath : exp.projectDir}</span>
          {#if exp.written}
            <div class="btns">
              <Button variant="pri" onclick={() => studio.sendArtifactToLab(exp.outputPath)}>
                Test in Device Lab
              </Button>
              <Button onclick={() => studio.sendArtifactToVerify(exp.outputPath)}>
                Inspect in Verify
              </Button>
            </div>
          {/if}
        </div>

        <div class="sect">
          <dl class="kv">
            <dt>Target adapter</dt><dd class="mono">{exp.targetId}</dd>
            <dt>Archive size</dt><dd>{formatBytes(exp.archiveBytes)} ({exp.entryCount} entries)</dd>
            <dt>Signed</dt><dd>{exp.signed ? 'Yes' : 'No (unsigned)'}</dd>
            <dt>Self-verification</dt><dd>{exp.verifyReport.ok ? 'Passed' : 'Failed'}</dd>
          </dl>
        </div>

        {#if exportModules.length}
          <div class="sect">
            <span class="h3">Generated module digests ({exportModules.length})</span>
            <div class="tblwrap">
              <table class="tbl">
                <thead>
                  <tr><th>Module</th><th>Impact</th><th>Files</th><th>SHA-256</th></tr>
                </thead>
                <tbody>
                  {#each exportModules as m (m.name)}
                    <tr>
                      <td class="mono">{m.name}</td>
                      <td class="mono">{m.impact}</td>
                      <td>{m.fileCount}</td>
                      <td class="mono hash">{m.sha256}</td>
                    </tr>
                  {/each}
                </tbody>
              </table>
            </div>
          </div>
        {/if}
      {/if}

      {#if studio.diffReport && diffImpact}
        {@const d = studio.diffReport}
        <div class="headband">
          <div class="titleline">
            <span class="h2">Archive diff</span>
            <span class="st {diffImpact.tone}"><i class="sq {diffImpact.tone}"></i>{diffImpact.label}</span>
            <Tag mono>{d.oldVersion} to {d.newVersion}</Tag>
          </div>
          <span class="note">{diffImpact.summary}</span>
        </div>

        <div class="sect">
          <dl class="kv">
            <dt>Same game</dt><dd>{d.sameGame ? 'Yes' : `No (${d.oldTitleId} -> ${d.newTitleId})`}</dd>
            <dt>Metadata changed</dt><dd>{d.metadataChanged ? 'Yes' : 'No'}</dd>
            <dt>Added / Modified / Removed</dt>
            <dd>{d.addedModules.length} / {d.modifiedModules.length} / {d.removedModules.length}</dd>
          </dl>

          {#if d.changes.length}
            <div class="tblwrap">
              <table class="tbl">
                <thead>
                  <tr><th>Module</th><th>Change</th><th>Impact</th><th>Old SHA-256</th><th>New SHA-256</th></tr>
                </thead>
                <tbody>
                  {#each d.changes as ch (ch.module + ch.kind)}
                    <tr>
                      <td class="mono">{ch.module}</td>
                      <td class="mono">{ch.kind}</td>
                      <td class="mono">{ch.impact}</td>
                      <td class="mono hash">{ch.oldSha256 ?? '-'}</td>
                      <td class="mono hash">{ch.newSha256 ?? '-'}</td>
                    </tr>
                  {/each}
                </tbody>
              </table>
            </div>
          {:else}
            <span class="note">No module digest differences between these two archives.</span>
          {/if}
        </div>
      {/if}

      {#if !studio.exportReport && !studio.diffReport}
        <div class="empty">
          <span class="h2">Ready to export or compare</span>
          <span class="note">Choose a universal mistel.toml project and target on the left to dry-run or export an unsigned archive, or compare two .pnk files.</span>
        </div>
      {/if}
    </section>
  </div>
{:else}
  <div class="split-wide">
    <section class="colpane">
      <div class="sect">
        <span class="h3">Content recipes</span>
        <span class="note">Inspect a dump file (MSBT, SARC/SZS, JSON, INI) and preview or apply conflict-free mistel-content-patch/1 recipes.</span>

        <div class="pickrow">
          <Field label="Local dump content file" mono placeholder="romfs/UI/Common.szs" bind:value={studio.contentPath} />
          <Button onclick={() => void pickContentTarget()}>Browse</Button>
        </div>
        <div class="pickrow">
          <Field label="Archive inner member (optional)" mono placeholder="Common.msbt" bind:value={studio.contentInner} />
          <Button disabled={studio.contentListing} onclick={() => void studio.inspectContent()}>
            {studio.contentListing ? 'Reading...' : 'Inspect file'}
          </Button>
        </div>
        {#if studio.contentListError}<p class="msg badbox">{studio.contentListError}</p>{/if}

        {#if studio.contentListReport}
          {@const cl = studio.contentListReport}
          <div class="box">
            <div class="titleline">
              <Tag mono>{cl.format}</Tag>
              {#if cl.wasYaz0}<Tag mono>Yaz0</Tag>{/if}
              {#if cl.endian}<Tag mono>{cl.endian}-endian</Tag>{/if}
              {#if cl.innerPath}<Tag mono>{cl.innerPath}</Tag>{/if}
              <span class="meta">{cl.entryCount} {cl.archiveMembers.length ? 'members' : 'entries'}</span>
              {#if cl.innerPath}
                <Button class="push" onclick={() => void studio.inspectContent('')}>Back to archive</Button>
              {/if}
            </div>
            <span class="meta mono hash">SHA-256: {cl.sha256}</span>
            {#if cl.archiveMembers.length}
              <div class="members">
                {#each cl.archiveMembers.slice(0, 80) as m (m.name)}
                  <button type="button" class="mem" onclick={() => void studio.inspectContent(m.name)}>
                    <span class="mono">{m.name}</span>
                    <span class="mem-right">
                      <span class="meta mono">{m.format} ({formatBytes(m.size)})</span>
                      <span class="mem-act">Open member</span>
                    </span>
                  </button>
                {/each}
              </div>
              {#if cl.archiveMembers.length > 80}
                <span class="meta">Showing first 80 of {cl.archiveMembers.length} archive members.</span>
              {/if}
            {:else if editableKind}
              <div class="editorbar">
                <Field
                  aria-label="Filter entries"
                  placeholder="Filter keys or values..."
                  bind:value={studio.contentSearch}
                />
                <span class="meta">
                  {filteredContentRows.length} / {contentEntryCount} entries
                  ({recipePreview.changedCount} edited)
                </span>
                {#if recipePreview.changedCount > 0}
                  <Button onclick={() => studio.resetAllEdits()}>Reset all</Button>
                {/if}
              </div>

              {#if filteredContentRows.length}
                <div class="tblwrap edwrap">
                  <table class="tbl">
                    <thead>
                      <tr><th>Key</th><th>Original Value</th><th>Edited Value</th><th>Action</th></tr>
                    </thead>
                    <tbody>
                      {#each filteredContentRows.slice(0, 200) as row (row.key)}
                        <tr class:dirty={row.dirty}>
                          <td class="mono ekey">{row.key}</td>
                          <td class="mono eval">{row.original}</td>
                          <td>
                            <input
                              type="text"
                              class="fld mono cellinp"
                              aria-label="Edit value for {row.key}"
                              value={row.current}
                              oninput={(e) => studio.setEntryEdit(row.key, e.currentTarget.value)}
                            />
                          </td>
                          <td>
                            <Button disabled={!row.dirty} onclick={() => studio.resetEntryEdit(row.key)}>
                              Reset
                            </Button>
                          </td>
                        </tr>
                      {/each}
                    </tbody>
                  </table>
                </div>
                {#if filteredContentRows.length > 200}
                  <span class="meta">Showing first 200 of {filteredContentRows.length} matching entries. Narrow the filter to view others.</span>
                {/if}
              {:else}
                <span class="note">No entries match the current filter.</span>
              {/if}

              <div class="draftbox">
                <div class="subhead">
                  <span class="h3">Recipe Draft &amp; Live TOML</span>
                  <span class="meta">
                    {recipePreview.changedCount} {recipePreview.changedCount === 1 ? 'changed entry' : 'changed entries'}
                  </span>
                </div>

                <div class="two">
                  <Field label="Patch id" mono placeholder="custom-content-patch" bind:value={studio.draftId} />
                  <Select label="Layer" options={RECIPE_LAYERS} bind:value={studio.draftLayer} />
                </div>

                <div class="two">
                  <Field
                    label="Feature flag (when, optional)"
                    mono
                    placeholder="feature:peanuts_online"
                    bind:value={studio.draftWhen}
                  />
                  <Field label="Locale" mono placeholder="en" bind:value={studio.draftLocale} />
                </div>

                <Checkbox bind:checked={studio.draftPinExpect}>
                  <span>Pin original SHA-256 (<span class="mono">expect_sha256</span>)</span>
                </Checkbox>

                <div class="pickrow">
                  <Field
                    label="Recipe output path (.toml)"
                    mono
                    placeholder="content/custom_patch.toml"
                    bind:value={recipeOutputPath}
                  />
                  <Button onclick={() => void pickRecipeOutput()}>Save as</Button>
                </div>

                <div class="btns">
                  <Button
                    variant="pri"
                    disabled={studio.saveBusy || !recipePreview.draft}
                    onclick={() => void handleSaveRecipe()}
                  >
                    {studio.saveBusy ? 'Saving...' : 'Save recipe (.toml)'}
                  </Button>
                </div>

                {#if studio.saveError}<p class="msg badbox">{studio.saveError}</p>{/if}
                {#if studio.lastSavedRecipe}
                  <p class="msg okbox">
                    Saved <span class="mono">{studio.lastSavedRecipe.patchId}</span> ({formatBytes(studio.lastSavedRecipe.bytes)}) to <span class="mono">{studio.lastSavedRecipe.outputPath}</span> and added it to Recipes.
                  </p>
                {/if}

                {#if recipePreview.toml}
                  <pre class="tomlpreview mono">{recipePreview.toml}</pre>
                {/if}
              </div>
            {:else}
              <span class="note">No editable entries in this file.</span>
            {/if}
          </div>
        {/if}

        <div class="subhead">
          <span class="h3">Recipes ({studio.recipePaths.length})</span>
          <Button onclick={() => void pickContentRecipes()}>Add recipe .toml</Button>
        </div>
        {#if studio.recipePaths.length}
          <div class="rlist">
            {#each studio.recipePaths as rp (rp)}
              <div class="ritem">
                <span class="mono rpath">{rp}</span>
                <button type="button" class="x" aria-label="Remove {rp}" onclick={() => studio.removeRecipe(rp)}>
                  <Icon name="close" size={14} />
                </button>
              </div>
            {/each}
          </div>
        {:else}
          <span class="note">No recipes added yet.</span>
        {/if}

        <div class="two">
          <Field label="Extra feature flags (comma separated)" mono placeholder="custom_hud" bind:value={studio.featuresInput} />
          <Field label="Locale" mono placeholder="en" bind:value={studio.locale} />
        </div>
        <div class="toggles">
          {#each COMMON_FEATURE_FLAGS as flag (flag)}
            <Checkbox
              bind:checked={() => studio.featureToggles.includes(flag), () => studio.toggleFeature(flag)}
            >
              <span class="mono">{flag}</span>
            </Checkbox>
          {/each}
        </div>

        <div class="pickrow">
          <Field label="Overlay output file (for Apply)" mono placeholder="overlay/Common.szs" bind:value={studio.contentOutput} />
          <Button onclick={() => void pickContentOutput()}>Save as</Button>
        </div>

        <div class="btns">
          <Button variant="pri" disabled={studio.contentBusy} onclick={() => void studio.previewContent()}>
            Preview merge
          </Button>
          <Button disabled={studio.contentBusy} onclick={() => void studio.applyContent()}>
            Apply to overlay
          </Button>
        </div>
        {#if studio.contentError}<p class="msg badbox">{studio.contentError}</p>{/if}

        {#if studio.contentMergeReport && contentConflict}
          {@const cm = studio.contentMergeReport}
          <div class="box">
            <div class="titleline">
              <Tag mono>{cm.format}</Tag>
              <span class="st {contentConflict.tone}"><i class="sq {contentConflict.tone}"></i>{contentConflict.text}</span>
              <span class="meta push">{cm.changed ? 'Changed' : 'Unchanged'}</span>
            </div>
            {#if studio.contentApplyReport}
              <span class="note ok">
                Written {formatBytes(studio.contentApplyReport.outputBytes)} to {studio.contentApplyReport.outputPath}
              </span>
            {/if}
            {#if cm.conflicts.length}
              <div class="subhead"><span class="h3 warn">Key conflicts</span></div>
              {#each cm.conflicts as c (c.target + c.key)}
                <div class="msg warnbox mono">
                  {c.target} [{c.key}]: {c.winnerRecipeId} overrides {c.loserRecipeId} ("{c.previousValue}" -> "{c.newValue}")
                </div>
              {/each}
            {/if}
            {#if cm.diffs.length}
              <div class="subhead"><span class="h3">Key diffs ({cm.diffs.length})</span></div>
              <div class="entries">
                {#each cm.diffs as diff (diff.target + diff.key + diff.recipeId)}
                  <div class="erow">
                    <span class="mono ekey">{diff.key}</span>
                    <span class="eval mono">{diff.before ?? 'null'} -> {diff.after} ({diff.recipeId})</span>
                  </div>
                {/each}
              </div>
            {/if}
            {#if cm.skippedRecipes.length}
              <div class="subhead"><span class="h3">Skipped ({cm.skippedRecipes.length})</span></div>
              {#each cm.skippedRecipes as sk (sk.id + sk.reason)}
                <div class="note mono">{sk.id}: {sk.reason} ({sk.detail})</div>
              {/each}
            {/if}
          </div>
        {/if}
      </div>
    </section>

    <section class="colpane">
      <div class="sect">
        <span class="h3">Native Screen Fill planner</span>
        <span class="note">Test display/screen.toml across target aspect ratios, Handheld/Docked modes, Android safe insets, and UI panes.</span>

        <div class="pickrow">
          <Field label="display/screen.toml" mono placeholder="project/display/screen.toml" bind:value={studio.screenTomlPath} />
          <Button onclick={() => void pickScreenToml()}>Browse</Button>
        </div>

        <div class="presets">
          {#each ASPECT_PRESETS as preset (preset)}
            <button
              type="button"
              class="preset"
              class:on={studio.aspect.trim() === preset}
              onclick={() => (studio.aspect = preset)}
            >{preset}</button>
          {/each}
        </div>

        <div class="two">
          <Field label="Target aspect ratio" mono placeholder="20:9 or 2.222" bind:value={studio.aspect} />
          <Select label="Operation mode" options={MODE_OPTIONS} bind:value={studio.displayMode} />
        </div>

        <Field label="Safe insets (left,top,right,bottom)" mono placeholder="0.02,0,0.02,0" bind:value={studio.insetsText} />

        <div class="two">
          <div class="pickrow">
            <Field
              label="UI panes JSON (optional)"
              mono
              placeholder="panes.json"
              disabled={Boolean(studio.displayBlytPath.trim())}
              bind:value={studio.panesJsonPath}
            />
            <Button disabled={Boolean(studio.displayBlytPath.trim())} onclick={() => void pickPanesJson()}>
              Browse
            </Button>
            {#if studio.panesJsonPath}<Button onclick={() => (studio.panesJsonPath = '')}>Clear</Button>{/if}
          </div>
          <div class="pickrow">
            <Field
              label="Nintendo .bflyt layout (optional)"
              mono
              placeholder="Hud.bflyt or Hud.szs!blyt/HudMain.bflyt"
              disabled={Boolean(studio.panesJsonPath.trim())}
              bind:value={studio.displayBlytPath}
            />
            <Button disabled={Boolean(studio.panesJsonPath.trim())} onclick={() => void pickBlytLayout()}>
              Browse
            </Button>
            {#if studio.displayBlytPath}<Button onclick={() => (studio.displayBlytPath = '')}>Clear</Button>{/if}
          </div>
        </div>
        {#if bothDisplayLayoutsSet}
          <p class="msg warnbox">Choose either UI panes JSON or a Nintendo .bflyt layout, not both.</p>
        {:else if studio.panesJsonPath.trim() || studio.displayBlytPath.trim()}
          <span class="note">Clear the active layout field to switch between panes.json and .bflyt.</span>
        {/if}

        <Button variant="pri" disabled={studio.displayBusy || bothDisplayLayoutsSet} onclick={() => void studio.planDisplay()}>
          {studio.displayBusy ? 'Planning...' : 'Compute display plan'}
        </Button>
        {#if studio.displayError}<p class="msg badbox">{studio.displayError}</p>{/if}

        {#if studio.displayReport}
          {@const dp = studio.displayReport}
          <div class="box">
            <div class="titleline">
              <span class="h2 mono">{dp.resolution.width} x {dp.resolution.height}</span>
              <Tag mono>{dp.grade}</Tag>
              <Tag mono>{dp.resolution.orientation}</Tag>
              {#if dp.resolution.clamped}<Tag>clamped</Tag>{/if}
              {#if dp.resolution.fallbackTo169}<Tag>16:9 fallback</Tag>{/if}
            </div>

            <dl class="kv">
              <dt>Strategy / Mode</dt><dd class="mono">{dp.resolution.strategy} ({dp.resolution.mode})</dd>
              <dt>Base / Align</dt><dd class="mono">{dp.resolution.baseWidth}x{dp.resolution.baseHeight} (align {dp.resolution.align})</dd>
              <dt>FOV mode</dt><dd class="mono">{dp.camera.fovMode}</dd>
              <dt>Aspect scale (X / Y)</dt><dd class="mono">{dp.camera.aspectScaleX} / {dp.camera.aspectScaleY}</dd>
              <dt>Movie fit</dt><dd class="mono">{dp.camera.movie.fitKind}: {formatRect(dp.camera.movie.pixels)}</dd>
            </dl>

            {#if dp.warnings.length}
              {#each dp.warnings as w, i (i)}<div class="msg warnbox">{w}</div>{/each}
            {/if}

            {#if dp.ui}
              <div class="subhead">
                <span class="h3">Re-anchored UI panes ({dp.ui.panes.length})</span>
                <span class="meta mono">safe rect {formatRect(dp.ui.safeRect)}</span>
              </div>
              {#if dp.ui.panes.length}
                <div class="tblwrap">
                  <table class="tbl">
                    <thead>
                      <tr><th>Pane</th><th>Role</th><th>Anchor</th><th>Placed</th><th>Delta</th></tr>
                    </thead>
                    <tbody>
                      {#each dp.ui.panes as p (p.id)}
                        <tr>
                          <td class="mono">{p.id}</td>
                          <td class="mono">{p.role}</td>
                          <td class="mono">{p.anchor}{p.safeAreaClamped ? ' (clamped)' : ''}</td>
                          <td class="mono">{formatRect(p.placed)}</td>
                          <td class="mono">{p.deltaX}, {p.deltaY}</td>
                        </tr>
                      {/each}
                    </tbody>
                  </table>
                </div>
              {/if}
              {#if dp.ui.warnings.length}
                {#each dp.ui.warnings as uw (uw.paneId + uw.code)}
                  <div class="msg warnbox mono">{uw.paneId}: {uw.message}</div>
                {/each}
              {/if}
            {/if}
          </div>
        {/if}
      </div>
    </section>
  </div>
{/if}

<style>
  .split { flex: 1; min-height: 0; display: grid; grid-template-columns: 360px minmax(0, 1fr); }
  .split-wide { flex: 1; min-height: 0; display: grid; grid-template-columns: minmax(0, 1fr) minmax(0, 1fr); }
  .panel { border-right: 1px solid var(--rule); overflow: auto; display: flex; flex-direction: column; }
  .canvas { overflow: auto; display: flex; flex-direction: column; }
  .colpane { border-right: 1px solid var(--rule); overflow: auto; display: flex; flex-direction: column; }
  .colpane:last-child { border-right: 0; }
  .last { border-bottom: 0; }
  .pickrow { display: flex; align-items: flex-end; gap: 8px; }
  .pickrow > :global(.f) { flex: 1; }
  .btns { display: flex; flex-wrap: wrap; gap: 8px; }
  .two { display: grid; grid-template-columns: minmax(0, 1fr) minmax(0, 1fr); gap: 8px; }
  .grid2 { display: grid; grid-template-columns: minmax(0, 1fr) minmax(0, 1fr); border-bottom: 1px solid var(--rule); }
  .grid2 > .sect { border-bottom: 0; border-right: 1px solid var(--rule); }
  .grid2 > .sect:last-child { border-right: 0; }
  .headband { padding: 16px 20px; border-bottom: 1px solid var(--rule); display: flex; flex-direction: column; gap: 6px; }
  .titleline { display: flex; align-items: center; flex-wrap: wrap; gap: 10px; }
  .subhead { display: flex; align-items: baseline; justify-content: space-between; gap: 8px; margin-top: 6px; }
  .empty { flex: 1; display: flex; flex-direction: column; align-items: center; justify-content: center; gap: 6px; padding: 32px; text-align: center; }
  .plainlist { list-style: none; padding: 0; margin: 0; display: flex; flex-direction: column; gap: 6px; }
  .msg { margin: 0; padding: 8px 10px; border-radius: var(--radius); font-size: 13px; border: 1px solid var(--rule); }
  .badbox { background: var(--badbg); color: var(--bad); border-color: #e9b5aa; }
  .warnbox { background: var(--warnbg); color: var(--warn); border-color: #ecd19e; }
  .okbox { background: var(--okbg, #eef6ee); color: var(--ok, #245c2a); border-color: #b7d7ba; }
  .tags { display: flex; flex-wrap: wrap; gap: 6px; }
  .cap { display: inline-flex; align-items: center; gap: 6px; padding: 3px 8px; border: 1px solid var(--rule); border-radius: var(--radius); font-size: 12px; background: var(--wash); }
  .cap.off { color: var(--ink3); }
  .tblwrap { overflow: auto; border: 1px solid var(--rule); border-radius: var(--radius); }
  .tbl { width: 100%; border-collapse: collapse; font-size: 13px; }
  .tbl th { text-align: left; padding: 7px 10px; background: var(--wash); border-bottom: 1px solid var(--rule); color: var(--ink2); font-weight: 500; white-space: nowrap; }
  .tbl td { padding: 7px 10px; border-bottom: 1px solid var(--rule); vertical-align: top; }
  .tbl tr:last-child td { border-bottom: 0; }
  .hash { font-size: 12px; color: var(--ink2); word-break: break-all; }
  .box { border: 1px solid var(--rule); border-radius: var(--radius); padding: 12px; background: var(--wash); display: flex; flex-direction: column; gap: 8px; }
  .members, .entries { display: flex; flex-direction: column; gap: 4px; max-height: 220px; overflow: auto; }
  .mem { display: flex; justify-content: space-between; align-items: center; gap: 8px; padding: 5px 8px; border: 1px solid var(--rule); border-radius: var(--radius); background: var(--paper); cursor: pointer; text-align: left; }
  .mem:hover { background: var(--sel); }
  .mem-right { display: inline-flex; align-items: center; gap: 10px; }
  .mem-act { font-size: 12px; color: var(--ink); font-weight: 500; }
  .editorbar { display: flex; align-items: center; gap: 8px; flex-wrap: wrap; }
  .editorbar > :global(.fld) { flex: 1; min-width: 180px; }
  .edwrap { max-height: 280px; background: var(--paper); }
  .cellinp { width: 100%; min-width: 140px; }
  tr.dirty td { background: var(--sel, #f4f7f1); }
  .draftbox { border-top: 1px solid var(--rule); padding-top: 10px; margin-top: 4px; display: flex; flex-direction: column; gap: 8px; }
  .tomlpreview { margin: 0; padding: 8px 10px; border: 1px solid var(--rule); border-radius: var(--radius); background: var(--paper); font-size: 12px; max-height: 180px; overflow: auto; white-space: pre-wrap; word-break: break-word; }
  .erow { display: grid; grid-template-columns: minmax(110px, auto) minmax(0, 1fr); gap: 8px; padding: 4px 6px; background: var(--paper); border-radius: var(--radius); font-size: 12px; }
  .ekey { font-weight: 500; overflow-wrap: anywhere; }
  .eval { color: var(--ink2); overflow-wrap: anywhere; }
  .rlist { display: flex; flex-direction: column; gap: 4px; }
  .ritem { display: flex; align-items: center; gap: 8px; padding: 5px 8px; border: 1px solid var(--rule); border-radius: var(--radius); background: var(--wash); }
  .rpath { flex: 1; font-size: 12px; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .x { border: 0; background: none; padding: 2px; cursor: pointer; color: var(--ink3); display: inline-flex; }
  .x:hover { color: var(--ink); }
  .toggles { display: flex; flex-wrap: wrap; gap: 12px; }
  .presets { display: flex; flex-wrap: wrap; gap: 6px; }
  .preset { height: 28px; padding: 0 10px; border: 1px solid var(--rule2); border-radius: var(--radius); background: var(--paper); font-family: var(--monof); font-size: 13px; cursor: pointer; }
  .preset:hover { background: var(--wash); }
  .preset.on { background: var(--ink); border-color: var(--ink); color: #ffffff; }
  .sect-tight { display: flex; flex-direction: column; gap: 6px; }
  .lbl { font-size: 12px; color: var(--ink2); font-weight: 500; }
  .targetlist { display: flex; flex-direction: column; gap: 6px; }
  .targetcard { display: flex; flex-direction: column; gap: 4px; padding: 9px 10px; border: 1px solid var(--rule); border-radius: var(--radius); background: var(--paper); text-align: left; cursor: pointer; }
  .targetcard:hover { background: var(--wash); }
  .targetcard.sel { border-color: var(--ink); background: var(--sel); }
</style>
