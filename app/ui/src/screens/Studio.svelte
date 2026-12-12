<script lang="ts">
  import { onMount } from 'svelte';
  import Button from '../components/Button.svelte';
  import Checkbox from '../components/Checkbox.svelte';
  import Field from '../components/Field.svelte';
  import Icon from '../components/Icon.svelte';
  import PageHeader from '../components/PageHeader.svelte';
  import ScreenFillCanvas from '../components/ScreenFillCanvas.svelte';
  import Segment from '../components/Segment.svelte';
  import Select from '../components/Select.svelte';
  import Tag from '../components/Tag.svelte';
  import { device } from '$lib/device/store.svelte';
  import { tauriSettings, type KeyRow } from '$lib/settings/api';
  import { signable } from '$lib/settings/model';
  import { inTauri } from '$lib/status.svelte';
  import {
    ASPECT_PRESETS,
    COMMON_FEATURE_FLAGS,
    RECIPE_LAYERS,
    SMOKE_ASPECT_PRESETS,
    SMOKE_DURATION_PRESETS,
    VERSION_PRESETS,
    conflictSummary,
    exportableTargets,
    extractExportModules,
    extractVerifyDetails,
    filterEntries,
    formatArtifactKind,
    formatBytes,
    impactLabel,
    inferRecipeKind,
    kitTargets,
    labTargetLabel,
    labTargetTone,
    signatureBadge,
    targetDisplayLabel,
    trustBadge,
    validationHeadline,
  } from '$lib/studio/model';
  import { studio } from '$lib/studio/store.svelte';
  import type { OperationMode, StudioSubView } from '$lib/studio/types';
  import { toasts } from '$lib/toasts.svelte';
  import { workspace } from '$lib/workspace.svelte';

  const SUB_VIEWS: { value: StudioSubView; label: string }[] = [
    { value: 'init', label: '1. Init' },
    { value: 'content', label: '2. Content' },
    { value: 'display', label: '3. Screen Fill' },
    { value: 'lab', label: '4. Device Lab' },
    { value: 'export', label: '5. Export & Verify' },
  ];

  const MODE_OPTIONS: { value: OperationMode; label: string }[] = [
    { value: 'handheld', label: 'Handheld (720p base)' },
    { value: 'docked', label: 'Docked (1080p base)' },
  ];

  const REHEARSE_OPTIONS: { value: 'rehearse' | 'live'; label: string }[] = [
    { value: 'rehearse', label: 'Rehearse (Dry Run)' },
    { value: 'live', label: 'Live' },
  ];

  const availableKitTargets = $derived(kitTargets(studio.targets));
  const exportTargets = $derived(
    availableKitTargets.length ? availableKitTargets : exportableTargets(studio.targets),
  );
  const targetOptions = $derived(
    exportTargets.map((t) => ({ value: t.id, label: targetDisplayLabel(t) })),
  );
  const selectedTargetInfo = $derived(
    exportTargets.find((t) => t.id === studio.exportTarget) ?? exportTargets[0] ?? null,
  );

  let signingKeys = $state<KeyRow[]>([]);
  const signingKeyOptions = $derived([
    { value: '', label: 'Unsigned (local test)' },
    ...signingKeys.map((k) => ({
      value: k.key_id,
      label: `Sign: ${k.name} (${k.key_id.slice(0, 8)})`,
    })),
  ]);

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
    if (inTauri) {
      void tauriSettings
        .keys()
        .then((rows) => {
          signingKeys = rows.filter(signable);
        })
        .catch(() => {
          signingKeys = [];
        });
    }
  });

  $effect(() => {
    if (studio.subView === 'lab' && !studio.labAdb && !studio.labDiscovering) {
      void studio.discoverLab(device.adb);
    }
  });

  $effect(() => {
    if (studio.subView !== 'display') return;
    const screenToml = studio.screenTomlPath.trim();
    const aspect = studio.aspect.trim();
    void studio.displayMode;
    void studio.insetsText;
    void studio.panesJsonPath;
    void studio.displayBlytPath;
    if (!screenToml || !aspect || bothDisplayLayoutsSet) return;
    const timer = setTimeout(() => {
      void studio.planDisplay();
    }, 100);
    return () => clearTimeout(timer);
  });

  async function pickDialog() {
    if (!inTauri) {
      toasts.show('File pickers need the Mistel window; type a path to test without Tauri.', 'warn');
      return null;
    }
    return import('@tauri-apps/plugin-dialog');
  }

  async function pickOpenProjectDir() {
    const d = await pickDialog();
    const picked = await d?.open({
      directory: true,
      multiple: false,
      title: 'Open an existing Kit Studio project folder (mistel.toml or kit.toml)',
    });
    if (typeof picked === 'string') {
      await studio.openProject(picked);
    }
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
      title: 'Select destination folder for kit project',
    });
    if (typeof picked === 'string') studio.initProjectDir = picked;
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
    const picked = await d?.save({ title: 'Save merged content overlay' });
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

  async function pickLabArtifact() {
    const d = await pickDialog();
    const picked = await d?.open({
      multiple: false,
      title: 'Select a .pnk kit archive to stage',
      filters: [{ name: 'Peanuts Native Kit', extensions: ['pnk'] }],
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

  async function pickProjectDir() {
    const d = await pickDialog();
    const picked = await d?.open({
      directory: true,
      multiple: false,
      title: 'Select a kit project folder (mistel.toml or kit.toml)',
    });
    if (typeof picked === 'string') {
      await studio.openProject(picked);
    }
  }

  async function pickExportOutput() {
    const d = await pickDialog();
    const ext = selectedTargetInfo?.extension ?? 'pnk';
    const picked = await d?.save({
      title: `Save .${ext} kit archive`,
      defaultPath: `kit.${ext}`,
      filters: [{ name: selectedTargetInfo?.name ?? 'Kit archive', extensions: [ext] }],
    });
    if (typeof picked === 'string') studio.exportOutput = picked;
  }

  async function pickArtifact() {
    const d = await pickDialog();
    const picked = await d?.open({
      multiple: false,
      title: 'Select a .pnk kit artifact to verify',
      filters: [{ name: 'Peanuts Native Kit', extensions: ['pnk'] }],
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

  async function runExportAction(dryRun: boolean) {
    if (studio.exportKeyId.trim()) {
      await studio.exportSignedProject(dryRun);
    } else {
      await studio.exportProject(dryRun);
    }
  }

  async function installAdbFromLab() {
    await device.installAdb();
    await studio.discoverLab(device.adb);
  }

  function formatRect(r: { x: number; y: number; w: number; h: number }): string {
    return `${Math.round(r.x)}, ${Math.round(r.y)} (${Math.round(r.w)} x ${Math.round(r.h)})`;
  }
</script>

<PageHeader
  title="Kit Studio"
  sub="Initialize game profile kits, edit content recipes, preview Native Screen Fill, smoke-test on hardware, and export signed .pnk packages"
>
  <Segment options={SUB_VIEWS} bind:value={studio.subView} label="Kit Studio steps" />
</PageHeader>

<div class="ctxbar">
  <div class="ctxmain">
    <span class="h3">Project context</span>
    {#if studio.activeProject}
      <Tag mono>{studio.activeProject.titleId}</Tag>
      <span class="mono ctxname">{studio.activeProject.name} v{studio.activeProject.version}</span>
      <span class="meta mono rpath" title={studio.activeProject.projectDir}>{studio.activeProject.projectDir}</span>
    {:else if studio.projectDir.trim()}
      <span class="mono rpath">{studio.projectDir}</span>
    {:else}
      <span class="note">No kit project open yet: initialize from a dump or open an existing folder.</span>
    {/if}
  </div>
  <div class="ctxact">
    <Button disabled={studio.openProjectBusy} onclick={() => void pickOpenProjectDir()}>
      {studio.openProjectBusy ? 'Opening...' : 'Open project'}
    </Button>
    <Segment
      options={REHEARSE_OPTIONS}
      bind:value={() => (studio.rehearseMode ? 'rehearse' : 'live'), (v) => (studio.rehearseMode = v === 'rehearse')}
      label="Lab execution mode"
    />
  </div>
</div>
{#if studio.openProjectError}
  <p class="msg badbox ctxerr">{studio.openProjectError}</p>
{/if}

{#if studio.subView === 'init'}
  <div class="split">
    <aside class="panel">
      <div class="sect">
        <span class="h3">1. Inspect Switch dump</span>
        <span class="note">Reads Title ID, NSO0 Build ID, engine hint, and RomFS layout in strict read-only mode.</span>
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
        <span class="h3">2. Initialize Kit project</span>
        <span class="note">Scaffolds mistel.toml, compat.toml, display/screen.toml, and profile/game.tsv with zero game files.</span>
        <div class="pickrow">
          <Field label="Kit project folder" mono placeholder="path/to/kit-project" bind:value={studio.initProjectDir} />
          <Button onclick={() => void pickInitProjectDir()}>Browse</Button>
        </div>
        <Field label="Kit name (optional)" placeholder="Auto-detected or custom name" bind:value={studio.initName} />

        <div class="sect-tight">
          <span class="lbl">Game build version label</span>
          <div class="presets">
            {#each VERSION_PRESETS as ver (ver)}
              <button
                type="button"
                class="preset"
                class:on={studio.initVersion.trim() === ver}
                aria-pressed={studio.initVersion.trim() === ver}
                onclick={() => (studio.initVersion = ver)}
              >
                {ver}
              </button>
            {/each}
          </div>
          <Field label="Custom version" mono placeholder="1.0.0" bind:value={studio.initVersion} />
        </div>

        <div class="sect-tight">
          <span class="lbl">Kit targets</span>
          <div class="presets">
            {#each exportTargets as tg (tg.id)}
              <button
                type="button"
                class="preset"
                class:on={studio.initTargets.includes(tg.id)}
                aria-pressed={studio.initTargets.includes(tg.id)}
                onclick={() => studio.toggleInitTarget(tg.id)}
              >
                {targetDisplayLabel(tg)}
              </button>
            {/each}
          </div>
        </div>

        <Checkbox bind:checked={studio.initForce}>
          <span>Overwrite existing files in destination folder</span>
        </Checkbox>

        <Button variant="pri" disabled={studio.initBusy} onclick={() => void studio.initProject()}>
          {studio.initBusy ? 'Initializing...' : 'Initialize kit project'}
        </Button>
        {#if studio.initError}<p class="msg badbox">{studio.initError}</p>{/if}
      </div>
    </aside>

    <section class="canvas">
      {#if studio.initReport}
        {@const ir = studio.initReport}
        <div class="headband">
          <div class="titleline">
            <span class="h2">Kit project initialized</span>
            <Tag mono>{ir.titleId}</Tag>
            {#each ir.targets as tg (tg)}<Tag mono>{tg}</Tag>{/each}
            <span class="st ok push"><i class="sq ok"></i>Ready</span>
          </div>
          <span class="meta mono">{ir.manifestPath}</span>
          <div class="btns">
            <Button variant="pri" onclick={() => (studio.subView = 'content')}>2. Edit Content</Button>
            <Button onclick={() => (studio.subView = 'display')}>3. Screen Fill</Button>
            <Button onclick={() => (studio.subView = 'lab')}>4. Device Lab</Button>
            <Button onclick={() => (studio.subView = 'export')}>5. Export &amp; Verify</Button>
          </div>
        </div>

        <div class="sect">
          <dl class="kv">
            <dt>Project folder</dt><dd class="mono">{ir.projectDir}</dd>
            <dt>Builds registered</dt><dd class="mono">{ir.builds.join(', ') || 'none'}</dd>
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
          <span class="h2">Initialize or open a Kit project</span>
          <span class="note">Inspect a local Switch dump and initialize a game profile project on the left, or click "Open project" above to resume an existing kit across all steps.</span>
        </div>
      {/if}
    </section>
  </div>
{:else if studio.subView === 'content'}
  <div class="split-wide">
    <section class="colpane">
      <div class="sect last">
        <span class="h3">Dump content inspector &amp; visual recipe editor</span>
        <span class="note">Inspect MSBT, BYML, SARC/SZS, JSON, or INI dump files and author conflict-free mistel-content-patch/1 recipes.</span>

        <div class="pickrow">
          <Field label="Local dump content file" mono placeholder="romfs/UI/Message/Common.szs" bind:value={studio.contentPath} />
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
      </div>
    </section>

    <section class="colpane">
      <div class="sect last">
        <div class="subhead">
          <span class="h3">Merge preview &amp; overlay output ({studio.recipePaths.length})</span>
          <Button onclick={() => void pickContentRecipes()}>Add recipe .toml</Button>
        </div>
        <span class="note">Test layered merge precedence, detect key collisions early, and emit a zero-game-data RomFS overlay copy.</span>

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
          <span class="note">No recipes added yet. Open a kit project or save/add a .toml recipe on the left.</span>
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
  </div>
{:else if studio.subView === 'display'}
  <div class="split">
    <aside class="panel">
      <div class="sect last">
        <span class="h3">Native Screen Fill controls</span>
        <span class="note">Preview how display/screen.toml adapts resolution, FOV, movie fit, and UI layouts across screen shapes and safe insets.</span>

        <div class="pickrow">
          <Field label="display/screen.toml" mono placeholder="project/display/screen.toml" bind:value={studio.screenTomlPath} />
          <Button onclick={() => void pickScreenToml()}>Browse</Button>
        </div>

        <div class="sect-tight">
          <span class="lbl">Target aspect presets</span>
          <div class="presets">
            {#each ASPECT_PRESETS as preset (preset)}
              <button
                type="button"
                class="preset"
                class:on={studio.aspect.trim() === preset}
                aria-pressed={studio.aspect.trim() === preset}
                onclick={() => (studio.aspect = preset)}
              >{preset}</button>
            {/each}
          </div>
        </div>

        <Field label="Custom aspect ratio" mono placeholder="20:9 or 2.222" bind:value={studio.aspect} />
        <Select label="Operation mode" options={MODE_OPTIONS} bind:value={studio.displayMode} />
        <Field label="Safe insets (left,top,right,bottom)" mono placeholder="0.02,0,0.02,0" bind:value={studio.insetsText} />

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

        {#if bothDisplayLayoutsSet}
          <p class="msg warnbox">Choose either UI panes JSON or a Nintendo .bflyt layout, not both.</p>
        {/if}

        <Button variant="pri" disabled={studio.displayBusy || bothDisplayLayoutsSet} onclick={() => void studio.planDisplay()}>
          {studio.displayBusy ? 'Computing...' : 'Compute display plan'}
        </Button>
        {#if studio.displayError}<p class="msg badbox">{studio.displayError}</p>{/if}
      </div>
    </aside>

    <section class="canvas">
      {#if studio.displayReport}
        {@const dp = studio.displayReport}
        <div class="headband">
          <div class="titleline">
            <span class="h2 mono">{dp.resolution.width} x {dp.resolution.height}</span>
            <Tag mono>{dp.grade}</Tag>
            <Tag mono>{dp.resolution.orientation}</Tag>
            {#if dp.resolution.clamped}<Tag>clamped</Tag>{/if}
            {#if dp.resolution.fallbackTo169}<Tag>16:9 fallback</Tag>{/if}
          </div>
          <span class="meta mono">
            {dp.resolution.strategy} ({dp.resolution.mode}) | Base {dp.resolution.baseWidth}x{dp.resolution.baseHeight} (align {dp.resolution.align}) | Movie: {dp.camera.movie.fitKind}
          </span>
        </div>

        <div class="sect">
          <ScreenFillCanvas report={dp} />

          <dl class="kv">
            <dt>FOV mode</dt><dd class="mono">{dp.camera.fovMode}</dd>
            <dt>Aspect scale (X / Y)</dt><dd class="mono">{dp.camera.aspectScaleX} / {dp.camera.aspectScaleY}</dd>
            <dt>Movie fit rectangle</dt><dd class="mono">{dp.camera.movie.fitKind}: {formatRect(dp.camera.movie.pixels)}</dd>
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
      {:else}
        <div class="empty">
          <span class="h2">No Screen Fill plan computed yet</span>
          <span class="note">Select display/screen.toml (and optionally a .bflyt layout) on the left to inspect the live viewport diagram and pane re-anchoring.</span>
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
                    ? 'ADB managed by Mistel'
                    : 'System ADB'
                  : 'ADB not found'}
              </span>
              {#if !studio.labAdb.found}
                <div class="btns push">
                  <Button
                    variant="pri"
                    disabled={device.busy === 'install-adb'}
                    onclick={() => void installAdbFromLab()}
                  >
                    {device.busy === 'install-adb' ? 'Installing...' : 'Install ADB'}
                  </Button>
                  <Button onclick={() => workspace.go('settings')}>Settings</Button>
                </div>
              {/if}
            </div>
            {#if studio.labAdb.path}
              <span class="meta mono hash">{studio.labAdb.path}</span>
            {:else if studio.labAdb.looked.length}
              <span class="note">Checked: {studio.labAdb.looked.join(', ')}</span>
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
                aria-pressed={studio.labSelectedTargetId === t.id}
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
            <div><strong>{validationHeadline(v)}</strong></div>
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
          <span class="st push {studio.rehearseMode ? 'warn' : 'ok'}">
            <i class="sq {studio.rehearseMode ? 'warn' : 'ok'}"></i>
            {studio.rehearseMode ? 'Rehearse (Dry Run)' : 'Live device mode'}
          </span>
        </div>
        <span class="note">Push .pnk kits to test/dev builds only, run DM_SAVE-isolated smoke passes across screen aspects, and pull compiled .seed caches. Switch Rehearse/Live in the context bar above.</span>
      </div>

      <div class="sect">
        <span class="h3">1. Stage or push kit</span>
        <div class="pickrow">
          <Field label="Kit file (.pnk)" mono placeholder="sample-v1.pnk" bind:value={studio.labArtifactPath} />
          <Button onclick={() => void pickLabArtifact()}>Browse</Button>
          {#if studio.exportReport?.written}
            <Button onclick={() => (studio.labArtifactPath = studio.exportReport?.outputPath ?? '')}>
              Use last export
            </Button>
          {/if}
        </div>
        <div class="btns">
          <Button
            variant="pri"
            disabled={studio.labPushing || !studio.labSelectedTargetId}
            onclick={() => void studio.pushLabArtifact(device.adb)}
          >
            {studio.labPushing ? 'Working...' : studio.rehearseMode ? 'Plan push (Dry Run)' : 'Push to test device'}
          </Button>
        </div>
        {#if studio.labPushError}<p class="msg badbox">{studio.labPushError}</p>{/if}
        {#if studio.labPushReport}
          {@const pr = studio.labPushReport}
          <div class="box">
            <div class="titleline">
              <Tag mono>.{pr.artifactKind}</Tag>
              <span class="st ok"><i class="sq ok"></i>{pr.pushed ? 'Staged on device' : 'Dry run plan ok'}</span>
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
          <div class="sect-tight">
            <span class="lbl">Seconds per aspect (5-120)</span>
            <div class="presets">
              {#each SMOKE_DURATION_PRESETS as sec (sec)}
                <button
                  type="button"
                  class="preset"
                  class:on={Number(studio.labSmokeSeconds) === sec}
                  aria-pressed={Number(studio.labSmokeSeconds) === sec}
                  onclick={() => (studio.labSmokeSeconds = String(sec))}
                >{sec}s</button>
              {/each}
            </div>
            <input
              type="number"
              min="5"
              max="120"
              class="fld mono"
              aria-label="Smoke seconds"
              bind:value={studio.labSmokeSeconds}
            />
          </div>
        </div>
        <div class="sect-tight">
          <span class="lbl">Aspect passes ({studio.labSmokeAspects.length} selected)</span>
          <div class="presets">
            {#each SMOKE_ASPECT_PRESETS as asp (asp)}
              <button
                type="button"
                class="preset"
                class:on={studio.labSmokeAspects.includes(asp)}
                aria-pressed={studio.labSmokeAspects.includes(asp)}
                onclick={() => studio.toggleSmokeAspect(asp)}
              >{asp}</button>
            {/each}
          </div>
        </div>
        <div class="pickrow">
          <Field label="Logs &amp; screenshots output folder (optional)" mono placeholder="smoke-out" bind:value={studio.labSmokeOutDir} />
          <Button onclick={() => void pickLabSmokeOut()}>Browse</Button>
          {#if studio.labSmokeOutDir}<Button onclick={() => (studio.labSmokeOutDir = '')}>Clear</Button>{/if}
        </div>
        <div class="btns">
          <Button
            variant="pri"
            disabled={studio.labSmoking || !studio.labSelectedTargetId}
            onclick={() => void studio.runLabSmoke(device.adb)}
          >
            {studio.labSmoking ? 'Running...' : studio.rehearseMode ? 'Plan smoke (Dry Run)' : 'Run live smoke'}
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
                    <tr><th>Aspect</th><th>Duration</th><th>FPS avg / p1</th><th>Missing shaders</th><th>Errors</th><th>Screenshot / Log</th></tr>
                  </thead>
                  <tbody>
                    {#each sr.runs as ar (ar.aspect)}
                      <tr>
                        <td class="mono">{ar.aspect}</td>
                        <td>{ar.durationSecs}s</td>
                        <td class="mono">{ar.fpsAvg !== null ? ar.fpsAvg.toFixed(1) : '-'} / {ar.fpsP1 !== null ? ar.fpsP1.toFixed(1) : '-'}</td>
                        <td>{ar.missingShaders.length}</td>
                        <td>{ar.errorLines.length}</td>
                        <td>
                          {#if ar.screenshotPath}
                            <div class="mono hash">{ar.screenshotPath}</div>
                          {:else}
                            <span class="meta">No screenshot</span>
                          {/if}
                          {#if ar.logExcerpt.length}
                            <details>
                              <summary class="meta">Log excerpt ({ar.logExcerpt.length})</summary>
                              <pre class="tomlpreview mono">{ar.logExcerpt.join('\n')}</pre>
                            </details>
                          {/if}
                        </td>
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
          <Field label="Output folder for .seed files" mono placeholder="kit-project/seeds" bind:value={studio.labSeedsOut} />
          <Button onclick={() => void pickLabSeedsOut()}>Browse</Button>
        </div>
        <div class="btns">
          <Button
            disabled={studio.labPulling || !studio.labSelectedTargetId}
            onclick={() => void studio.pullLabSeeds(device.adb)}
          >
            {studio.labPulling ? 'Pulling...' : studio.rehearseMode ? 'Plan seed pull (Dry Run)' : 'Pull seeds'}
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
{:else}
  <div class="split">
    <aside class="panel">
      <div class="sect">
        <span class="h3">Export kit package (.pnk)</span>
        <span class="note">Validate and export a Peanuts Native Kit (unsigned for local tests or signed via Mistel keychain for Trusted Creator tier).</span>
        <div class="pickrow">
          <Field label="Kit project folder" mono placeholder="path/to/kit-project" bind:value={studio.projectDir} />
          <Button onclick={() => void pickProjectDir()}>Browse</Button>
        </div>
        {#if targetOptions.length}
          <Select label="Kit target" options={targetOptions} bind:value={studio.exportTarget} />
          {#if selectedTargetInfo}
            <span class="note">{selectedTargetInfo.description}</span>
          {/if}
        {:else}
          <span class="note">{studio.targetsError ?? 'Loading registered kit targets...'}</span>
        {/if}
        <Select label="Signing key" options={signingKeyOptions} bind:value={studio.exportKeyId} />
        <div class="pickrow">
          <Field
            label="Output .pnk path"
            mono
            placeholder={selectedTargetInfo ? `kit.${selectedTargetInfo.extension}` : 'kit.pnk'}
            bind:value={studio.exportOutput}
          />
          <Button onclick={() => void pickExportOutput()}>Save as</Button>
        </div>
        <div class="btns">
          <Button disabled={studio.exporting} onclick={() => void runExportAction(true)}>
            Check (Dry Run)
          </Button>
          <Button variant="pri" disabled={studio.exporting} onclick={() => void runExportAction(false)}>
            {studio.exportKeyId ? 'Export Signed (.pnk)' : 'Export Unsigned (.pnk)'}
          </Button>
        </div>
        {#if studio.exportError}<p class="msg badbox">{studio.exportError}</p>{/if}
      </div>

      <div class="sect">
        <span class="h3">Verify .pnk kit</span>
        <span class="note">Inspect container integrity, signature, capability gates, and optional local dump match.</span>
        <div class="pickrow">
          <Field label="Kit file (.pnk)" mono placeholder="kit.pnk" bind:value={studio.verifyPath} />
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
        <Button disabled={studio.verifying} onclick={() => void studio.verify()}>
          {studio.verifying ? 'Verifying...' : 'Verify kit'}
        </Button>
        {#if studio.verifyError}<p class="msg badbox">{studio.verifyError}</p>{/if}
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
        <Button disabled={studio.diffing} onclick={() => void studio.diff()}>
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
            <span class="st {exp.signed ? 'ok' : 'warn'}">
              <i class="sq {exp.signed ? 'ok' : 'warn'}"></i>
              {exp.signed ? 'Signed' : 'Unsigned'}
            </span>
            <span class="st {exp.verifyReport.ok ? 'ok' : 'bad'}">
              <i class="sq {exp.verifyReport.ok ? 'ok' : 'bad'}"></i>
              {exp.written ? 'Written' : 'Dry run valid'}
            </span>
          </div>
          <span class="meta mono">{exp.written ? exp.outputPath : exp.projectDir}</span>
          {#if exp.written}
            <div class="btns">
              <Button variant="pri" onclick={() => studio.sendArtifactToLab(exp.outputPath)}>
                Test in Device Lab
              </Button>
              <Button onclick={() => { studio.verifyPath = exp.outputPath; void studio.verify(); }}>
                Run full Verify here
              </Button>
            </div>
          {/if}
        </div>

        <div class="sect">
          <dl class="kv">
            <dt>Target adapter</dt><dd class="mono">{exp.targetId}</dd>
            <dt>Archive size</dt><dd>{formatBytes(exp.archiveBytes)} ({exp.entryCount} entries)</dd>
            <dt>Trust tier</dt><dd class="mono">{exp.verifyReport.trustTier}</dd>
            <dt>Self-verification</dt><dd>{exp.verifyReport.ok ? 'Passed' : 'Failed'}</dd>
          </dl>

          {#if exportModules.length}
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
          {/if}
        </div>
      {/if}

      {#if studio.verifyReport && verifyDetails && verifyTrustBadge}
        {@const r = studio.verifyReport}
        <div class="headband">
          <div class="titleline">
            <span class="h2">{r.identity.name ?? r.identity.id ?? 'Verified kit'}</span>
            <Tag mono>{formatArtifactKind(r.artifactKind)}</Tag>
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
              <span class="note">No capability table declared in this kit.</span>
            {/if}

            {#if verifyDetails.compat?.present}
              <span class="h3 subhead">Compatibility</span>
              <dl class="kv">
                <dt>Status</dt><dd class="mono">{verifyDetails.compat.status ?? 'unknown'}</dd>
                <dt>Confidence</dt><dd class="mono">{verifyDetails.compat.confidence ?? 'unknown'}</dd>
                <dt>Recommended</dt><dd class="mono">{verifyDetails.compat.recommendedVersion ?? 'none'}</dd>
                <dt>Tested versions</dt><dd class="mono">{verifyDetails.compat.testedVersions.join(', ') || 'none'}</dd>
              </dl>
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

      {#if !studio.exportReport && !studio.verifyReport && !studio.diffReport}
        <div class="empty">
          <span class="h2">Export, sign, verify, or diff .pnk kits</span>
          <span class="note">Export an unsigned or creator-signed .pnk package, verify any external kit against your local dump and trust list, or measure granular module updates between versions.</span>
        </div>
      {/if}
    </section>
  </div>
{/if}

<style>
  .ctxbar { display: flex; align-items: center; justify-content: space-between; gap: 12px; padding: 8px 20px; border-bottom: 1px solid var(--rule); background: var(--wash); flex-wrap: wrap; }
  .ctxmain { display: flex; align-items: center; gap: 10px; min-width: 0; flex: 1; flex-wrap: wrap; }
  .ctxname { font-size: 13px; font-weight: 600; }
  .ctxact { display: flex; align-items: center; gap: 8px; flex-wrap: wrap; }
  .ctxerr { margin: 8px 20px 0; }
  .split { flex: 1; min-height: 0; display: grid; grid-template-columns: 380px minmax(0, 1fr); }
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
  .badbox { background: var(--badbg); color: var(--bad); border-color: var(--badline); }
  .warnbox { background: var(--warnbg); color: var(--warn); border-color: var(--warnline); }
  .okbox { background: var(--okbg); color: var(--ok); border-color: var(--okline); }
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
  tr.dirty td { background: var(--sel); }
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
