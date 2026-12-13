<script lang="ts">
  import Button from '../../components/Button.svelte';
  import Field from '../../components/Field.svelte';
  import InspectorSection from '../../components/InspectorSection.svelte';
  import State from '../../components/State.svelte';
  import type { Fit } from '../../components/FitCell.svelte';
  import { formatBytes } from '$lib/studio/model';
  import { studio } from '$lib/studio/store.svelte';
  import type { EngineHoldSpec, RuntimeConfigDoc } from '$lib/studio/types';

  const ENGINE_FAMILIES = [
    'sead',
    'unity_2018',
    'unity_2020',
    'ue4',
    'ue5',
    'monolith',
    're_engine',
    'ktgl',
    'custom',
  ] as const;

  const MEM_MODES = [
    { value: '', label: 'Auto' },
    { value: 'standard', label: 'standard' },
    { value: 'large_pool', label: 'large_pool' },
    { value: 'sparse_heavy', label: 'sparse_heavy' },
  ] as const;

  const BACKENDS = ['turnip', 'qualcomm_stock', 'mali_stock', 'mali_panvk', 'xclipse'] as const;

  const PATCH_TEMPLATES: { id: string; label: string; snippet: string }[] = [
    {
      id: 'fps_interval',
      label: '+ fps_interval',
      snippet: `
[[op]]
id = "fps-interval"
op = "fps_interval"
module = "main"
site = 0x1000
expect = "1F 20 03 D5"
mode = "from_target_fps"
`,
    },
    {
      id: 'nop_pattern',
      label: '+ nop (pattern)',
      snippet: `
[[op]]
id = "nop-check"
op = "nop"
module = "main"
site = { find = "AA ?? CC DD", offset = 0, section = "code" }
count = 1
expect = "AA BB CC DD"
`,
    },
    {
      id: 'aspect_float',
      label: '+ aspect_float',
      snippet: `
[[op]]
id = "aspect-float"
op = "aspect_float"
module = "main"
site = 0x2000
expect = "39 8E E3 3F"
aspect_source = "target_aspect"
`,
    },
    {
      id: 'mov_imm',
      label: '+ mov_imm',
      snippet: `
[[op]]
id = "mov-imm"
op = "mov_imm"
module = "main"
site = 0x3000
expect = "00 00 80 52"
reg = "w0"
value = 1
`,
    },
  ];

  // Local editable form state synced whenever studio.runtimeDoc reloads.
  let syncedDoc: RuntimeConfigDoc | null = null;
  let present = $state(false);
  let engineFamily = $state('custom');
  let enginePreset = $state('');
  let memMode = $state('');
  let spinBudgetUs = $state('');
  let appPoolBytes = $state('');
  let heapSizeBytes = $state('');
  let stackSizeKb = $state('');
  let engineBaseline = $state('');
  let engineHolds = $state<EngineHoldSpec[]>([]);
  let holdGate = $state('');
  let holdReason = $state('');
  let policiesGpuText = $state('');
  let policiesNvnText = $state('');
  let policiesHostText = $state('');
  let policiesPowerText = $state('');
  let driverBackend = $state<(typeof BACKENDS)[number]>('turnip');
  let driverTexts = $state<Record<string, string>>({
    turnip: '',
    qualcomm_stock: '',
    mali_stock: '',
    mali_panvk: '',
    xclipse: '',
  });
  let legacyEnvText = $state('');
  let showLegacy = $state(false);

  function mapToLines(map: Record<string, string> | undefined): string {
    if (!map) return '';
    return Object.entries(map)
      .sort(([a], [b]) => a.localeCompare(b))
      .map(([k, v]) => `${k} = ${v}`)
      .join('\n');
  }

  function linesToMap(text: string): Record<string, string> {
    const out: Record<string, string> = {};
    for (const raw of text.split(/\r?\n/)) {
      const line = raw.trim();
      if (!line || line.startsWith('#')) continue;
      const eq = line.indexOf('=');
      if (eq <= 0) continue;
      const k = line.slice(0, eq).trim();
      const v = line.slice(eq + 1).trim();
      if (k) out[k] = v;
    }
    return out;
  }

  function optInt(text: string): number | null {
    const t = text.trim();
    if (!t) return null;
    const n = Number.parseInt(t, 10);
    return Number.isFinite(n) && n >= 0 ? n : null;
  }

  $effect(() => {
    const doc = studio.runtimeDoc;
    if (!doc || doc === syncedDoc) return;
    syncedDoc = doc;
    present = doc.present;
    engineFamily = doc.engineFamily || 'custom';
    enginePreset = doc.enginePreset ?? '';
    memMode = doc.memMode ?? '';
    spinBudgetUs = doc.spinBudgetUs !== null ? String(doc.spinBudgetUs) : '';
    appPoolBytes = doc.appPoolBytes !== null ? String(doc.appPoolBytes) : '';
    heapSizeBytes = doc.heapSizeBytes !== null ? String(doc.heapSizeBytes) : '';
    stackSizeKb = doc.stackSizeKb !== null ? String(doc.stackSizeKb) : '';
    engineBaseline = doc.engineBaseline !== null ? String(doc.engineBaseline) : '';
    engineHolds = doc.engineHolds.map((h) => ({ gate: h.gate, reason: h.reason }));
    policiesGpuText = mapToLines(doc.policiesGpu);
    policiesNvnText = mapToLines(doc.policiesNvn);
    policiesHostText = mapToLines(doc.policiesHost);
    policiesPowerText = mapToLines(doc.policiesPower);
    const nextDrivers: Record<string, string> = {};
    for (const b of BACKENDS) {
      nextDrivers[b] = mapToLines(doc.driverOverrides[b]);
    }
    for (const [b, m] of Object.entries(doc.driverOverrides)) {
      if (!(b in nextDrivers)) nextDrivers[b] = mapToLines(m);
    }
    driverTexts = nextDrivers;
    legacyEnvText = mapToLines(doc.legacyEnv);
    if (Object.keys(doc.legacyEnv).length > 0) showLegacy = true;
  });

  function buildDoc(): RuntimeConfigDoc {
    const driverOverrides: Record<string, Record<string, string>> = {};
    for (const [b, text] of Object.entries(driverTexts)) {
      const m = linesToMap(text);
      if (Object.keys(m).length > 0) driverOverrides[b] = m;
    }
    return {
      present,
      engineFamily: engineFamily.trim() || 'custom',
      enginePreset: enginePreset.trim() || null,
      memMode: memMode.trim() || null,
      appPoolBytes: optInt(appPoolBytes),
      heapSizeBytes: optInt(heapSizeBytes),
      stackSizeKb: optInt(stackSizeKb),
      spinBudgetUs: optInt(spinBudgetUs),
      policiesGpu: linesToMap(policiesGpuText),
      policiesNvn: linesToMap(policiesNvnText),
      policiesHost: linesToMap(policiesHostText),
      policiesPower: linesToMap(policiesPowerText),
      driverOverrides,
      legacyEnv: linesToMap(legacyEnvText),
      engineBaseline: optInt(engineBaseline),
      engineHolds: engineHolds
        .map((h) => ({ gate: h.gate.trim(), reason: h.reason.trim() }))
        .filter((h) => h.gate.length > 0),
    };
  }

  async function handleSaveRuntime() {
    await studio.saveRuntime(buildDoc());
  }

  function addHold() {
    const gate = holdGate.trim();
    if (!gate) return;
    engineHolds = [...engineHolds, { gate, reason: holdReason.trim() }];
    holdGate = '';
    holdReason = '';
  }

  function removeHold(index: number) {
    engineHolds = engineHolds.filter((_, i) => i !== index);
  }

  function appendTemplate(snippet: string) {
    const base = studio.patchesToml.trimEnd();
    studio.patchesToml = (base || 'format = "patch-ops/1"') + '\n' + snippet.trim() + '\n';
  }

  function patchFit(status: string): Fit {
    if (status === 'ok') return 'ok';
    if (status === 'no_dump' || status === 'no_site') return 'off';
    return 'bad';
  }

  const pr = $derived(studio.patchesReport);
  const hasProject = $derived(!!(studio.activeProject?.projectDir ?? studio.projectDir).trim());
  const legacyCount = $derived(Object.keys(linesToMap(legacyEnvText)).length);
</script>

<div class="ks-work">
  <section class="ks-left">
    <div class="ks-bar">
      <span class="h3">{studio.activeProject ? studio.activeProject.name : 'No project open'}</span>
      <span class="meta">
        {studio.dumpLink?.state === 'linked' ? 'Linked dump ready for expect checks' : 'No linked dump'}
      </span>
      <span class="push"></span>
      {#if hasProject}
        <Button class="sm" disabled={studio.runtimeBusy || studio.patchesBusy} onclick={() => void studio.loadProfile()}>
          Reload
        </Button>
      {/if}
    </div>

    <div class="ks-pad">
      {#if !hasProject}
        <div class="ks-empty">
          <span class="h3">Open or create a kit project first</span>
          <span class="meta">
            Engine baselines, typed runtime policies, and patch-ops rules live inside a kit project.
          </span>
          <div class="ks-line">
            <Button variant="pri" onclick={() => (studio.subView = 'init')}>Go to Init</Button>
          </div>
        </div>
      {:else if !studio.runtimeDoc}
        <div class="ks-empty">
          <span class="meta">{studio.runtimeBusy ? 'Loading profile...' : 'Profile data not loaded yet.'}</span>
          {#if !studio.runtimeBusy}
            <div class="ks-line">
              <Button onclick={() => void studio.loadProfile()}>Load profile</Button>
            </div>
          {/if}
        </div>
      {:else}
        <div class="ks-box">
          <div class="ks-bh">
            <span class="h3">Engine baseline and holds</span>
            <span class="meta push">kit.toml [abi]</span>
          </div>
          <div class="ks-pad">
            <div class="grid2">
              <Field label="Engine baseline epoch" bind:value={engineBaseline} mono placeholder="e.g. 14" />
              <div class="f">
                <span>Active holds</span>
                <span class="meta">{engineHolds.length ? `${engineHolds.length} hold(s) pinned` : 'None'}</span>
              </div>
            </div>
            {#if engineHolds.length > 0}
              {#each engineHolds as hold, i (`${hold.gate}-${i}`)}
                <div class="ks-bl holdrow">
                  <span class="mono">{hold.gate}</span>
                  <span class="meta">{hold.reason || 'No reason recorded'}</span>
                  <Button class="sm" onclick={() => removeHold(i)}>Remove</Button>
                </div>
              {/each}
            {/if}
            <div class="holdadd">
              <Field label="Hold gate" bind:value={holdGate} mono placeholder="audio_pacing" />
              <Field label="Reason" bind:value={holdReason} placeholder="Why this gate stays held" />
              <Button onclick={addHold} disabled={!holdGate.trim()}>Add hold</Button>
            </div>
          </div>
        </div>

        <div class="ks-box">
          <div class="ks-bh">
            <span class="h3">Runtime config (profile/runtime.toml)</span>
            <span class="meta">Play-class tuning without rebuild</span>
            <span class="push"></span>
            <Button class="sm" disabled={studio.profileCompiling || studio.runtimeBusy} onclick={() => void studio.compileProfilePreview()}>
              {studio.profileCompiling ? 'Compiling' : 'Test profile.bin'}
            </Button>
            <Button variant="pri" class="sm" disabled={studio.runtimeBusy} onclick={() => void handleSaveRuntime()}>
              {studio.runtimeBusy ? 'Saving' : 'Save runtime'}
            </Button>
          </div>
          <div class="ks-pad">
            {#if studio.runtimeError}
              <div class="errline">{studio.runtimeError}</div>
            {/if}
            {#if studio.profileCompileError}
              <div class="errline">{studio.profileCompileError}</div>
            {/if}
            <div class="f">
              <span>Engine family</span>
              <div class="ks-chips">
                {#each ENGINE_FAMILIES as fam (fam)}
                  <button
                    type="button"
                    class="ks-chip"
                    class:on={engineFamily === fam}
                    onclick={() => (engineFamily = fam)}
                  >
                    {fam}
                  </button>
                {/each}
              </div>
            </div>
            <div class="grid2">
              <Field label="Engine preset" bind:value={enginePreset} mono placeholder="sead_lean_v1" />
              <Field label="Spin budget (us)" bind:value={spinBudgetUs} mono placeholder="500" />
            </div>
            <div class="f">
              <span>Memory mode</span>
              <div class="ks-chips">
                {#each MEM_MODES as m (m.value)}
                  <button
                    type="button"
                    class="ks-chip"
                    class:on={memMode === m.value}
                    onclick={() => (memMode = m.value)}
                  >
                    {m.label}
                  </button>
                {/each}
              </div>
            </div>
            <div class="grid3">
              <Field label="App pool bytes" bind:value={appPoolBytes} mono placeholder="optional" />
              <Field label="Heap size bytes" bind:value={heapSizeBytes} mono placeholder="optional" />
              <Field label="Stack size KB" bind:value={stackSizeKb} mono placeholder="optional" />
            </div>
            <div class="grid2">
              <label class="f">
                [policies.gpu] (key = value)
                <textarea class="fld mono kv" bind:value={policiesGpuText} placeholder="tex_residency = balanced"></textarea>
              </label>
              <label class="f">
                [policies.nvn] (key = value)
                <textarea class="fld mono kv" bind:value={policiesNvnText} placeholder="pso_prewarm = true"></textarea>
              </label>
              <label class="f">
                [policies.host] (key = value)
                <textarea class="fld mono kv" bind:value={policiesHostText} placeholder="thread_pacing = tight"></textarea>
              </label>
              <label class="f">
                [policies.power] (key = value)
                <textarea class="fld mono kv" bind:value={policiesPowerText} placeholder="gpu_floor = low"></textarea>
              </label>
            </div>
            <div class="f">
              <span>[driver_overrides.{driverBackend}]</span>
              <div class="ks-chips">
                {#each BACKENDS as b (b)}
                  <button
                    type="button"
                    class="ks-chip"
                    class:on={driverBackend === b}
                    onclick={() => (driverBackend = b)}
                  >
                    {b}
                  </button>
                {/each}
              </div>
              <textarea
                class="fld mono kv"
                bind:value={driverTexts[driverBackend]}
                placeholder="key = value for {driverBackend}"
              ></textarea>
            </div>
            <div class="ks-line">
              <Button class="sm" onclick={() => (showLegacy = !showLegacy)}>
                {showLegacy ? 'Hide legacy env' : `Show legacy env (${legacyCount})`}
              </Button>
              {#if studio.profileCompileReport || studio.profileCompileError}
      {@const cp = studio.profileCompileReport}
      <InspectorSection title="Compiled profile.bin" meta={cp ? (cp.ok ? formatBytes(cp.byteLen) : 'failed') : 'error'}>
        {#if studio.profileCompileError}
          <div class="errline">{studio.profileCompileError}</div>
        {/if}
        {#if cp}
          <State fit={cp.ok ? 'ok' : 'bad'}>
            {cp.ok ? `${cp.magic} v${cp.formatVersion} compiled` : 'Compilation failed'}
          </State>
          <div class="ks-mon">
            <div><span class="meta">Size</span><div class="v">{cp.byteLen} B</div></div>
            <div><span class="meta">Overrides</span><div class="v">{cp.driverOverrideCount}</div></div>
            <div><span class="meta">Legacy env</span><div class="v">{cp.legacyEnvCount}</div></div>
          </div>
          <dl class="cp-kv">
            <dt>SHA-256</dt><dd class="mono">{cp.sha256.slice(0, 16)}...</dd>
            <dt>Format</dt><dd class="mono">{cp.magic} v{cp.formatVersion}</dd>
            <dt>Engine family</dt><dd class="mono">{cp.engineFamily}</dd>
            <dt>Memory mode</dt><dd class="mono">{cp.memMode || 'auto'}</dd>
            <dt>Spin budget</dt><dd class="mono">{cp.spinBudgetUs} us</dd>
          </dl>
        {/if}
      </InspectorSection>
    {/if}

    {#if studio.runtimeSaved}
                <span class="meta mono">Saved {studio.runtimeSaved.runtimePath}</span>
              {/if}
            </div>
            {#if showLegacy}
              <label class="f">
                [legacy_env] (escape hatch only)
                <textarea class="fld mono kv" bind:value={legacyEnvText} placeholder="DM_VK_FLAG = 1"></textarea>
              </label>
            {/if}
          </div>
        </div>

        <div class="ks-box">
          <div class="ks-bh">
            <span class="h3">Typed patches (profile/patches.toml)</span>
            <span class="meta">
              {pr ? `${pr.typedOpCount} ops, ${pr.rawCutCount} cuts` : 'patch-ops/1'}
            </span>
            <span class="push"></span>
            <Button class="sm" disabled={studio.patchesBusy} onclick={() => void studio.checkPatches()}>
              Check dump
            </Button>
            <Button variant="pri" class="sm" disabled={studio.patchesBusy} onclick={() => void studio.savePatches()}>
              {studio.patchesBusy ? 'Saving' : 'Save patches'}
            </Button>
          </div>
          <div class="ks-pad">
            {#if studio.patchesError}
              <div class="errline">{studio.patchesError}</div>
            {/if}
            <div class="ks-chips">
              {#each PATCH_TEMPLATES as tpl (tpl.id)}
                <button type="button" class="ks-chip" onclick={() => appendTemplate(tpl.snippet)}>
                  {tpl.label}
                </button>
              {/each}
            </div>
            <textarea
              class="fld mono patbox"
              spellcheck="false"
              bind:value={studio.patchesToml}
              placeholder='format = "patch-ops/1"'
            ></textarea>
          </div>
        </div>
      {/if}
    </div>
  </section>

  <aside class="ks-insp">
    <InspectorSection
      title="Dump expect check"
      meta={pr?.dumpChecked ? `${pr.matchedCount} matched, ${pr.failedCount} failed` : 'Syntax and expect'}
    >
      {#if !pr}
        <span class="meta">Save or check profile/patches.toml to see module expect byte verification.</span>
      {:else}
        <State fit={!pr.valid ? 'bad' : pr.dumpChecked && pr.items.length > 0 ? 'ok' : 'off'}>
          {#if pr.parseError}
            Parse error
          {:else if !pr.present}
            No profile/patches.toml yet
          {:else if !pr.dumpChecked}
            Syntax valid (link a dump to verify bytes)
          {:else if pr.valid}
            All expect bytes match dump ({pr.matchedCount})
          {:else}
            {pr.failedCount} patch rule(s) failed dump check
          {/if}
        </State>

        {#if pr.parseError}
          <div class="errline mono">{pr.parseError}</div>
        {/if}

        <div class="ks-mon">
          <div><span class="meta">Matched</span><div class="v">{pr.matchedCount}</div></div>
          <div><span class="meta">Failed</span><div class="v">{pr.failedCount}</div></div>
          <div><span class="meta">Rules</span><div class="v">{pr.typedOpCount + pr.rawCutCount}</div></div>
        </div>

        {#if pr.items.length === 0}
          <span class="meta">No ops or raw cuts declared yet.</span>
        {:else}
          <div class="ks-box">
            {#each pr.items as item, idx (`${item.id ?? item.opName}-${idx}`)}
              <div class="pitem">
                <div class="ks-line">
                  <span class="mono">{item.id ?? item.opName}</span>
                  <span class="meta">{item.kind} ({item.opName})</span>
                  <span class="push"><State fit={patchFit(item.status)}>{item.status}</State></span>
                </div>
                <div class="meta mono">
                  {item.module} @ {item.siteDesc}
                  {#if item.resolvedOffset !== null}
                    {' -> '}0x{item.resolvedOffset.toString(16).toUpperCase()}
                  {/if}
                </div>
                {#if item.expectedHex || item.actualHex}
                  <div class="hexpair mono">
                    {#if item.expectedHex}<span>expect: {item.expectedHex}</span>{/if}
                    {#if item.actualHex}<span>actual: {item.actualHex}</span>{/if}
                  </div>
                {/if}
                <div class="meta">{item.detail}</div>
              </div>
            {/each}
          </div>
        {/if}
      {/if}
    </InspectorSection>

    {#if studio.profileCompileReport || studio.profileCompileError}
      {@const cp = studio.profileCompileReport}
      <InspectorSection title="Compiled profile.bin" meta={cp ? (cp.ok ? formatBytes(cp.byteLen) : 'failed') : 'error'}>
        {#if studio.profileCompileError}
          <div class="errline">{studio.profileCompileError}</div>
        {/if}
        {#if cp}
          <State fit={cp.ok ? 'ok' : 'bad'}>
            {cp.ok ? `${cp.magic} v${cp.formatVersion} compiled` : 'Compilation failed'}
          </State>
          <div class="ks-mon">
            <div><span class="meta">Size</span><div class="v">{cp.byteLen} B</div></div>
            <div><span class="meta">Overrides</span><div class="v">{cp.driverOverrideCount}</div></div>
            <div><span class="meta">Legacy env</span><div class="v">{cp.legacyEnvCount}</div></div>
          </div>
          <dl class="cp-kv">
            <dt>SHA-256</dt><dd class="mono">{cp.sha256.slice(0, 16)}...</dd>
            <dt>Format</dt><dd class="mono">{cp.magic} v{cp.formatVersion}</dd>
            <dt>Engine family</dt><dd class="mono">{cp.engineFamily}</dd>
            <dt>Memory mode</dt><dd class="mono">{cp.memMode || 'auto'}</dd>
            <dt>Spin budget</dt><dd class="mono">{cp.spinBudgetUs} us</dd>
          </dl>
        {/if}
      </InspectorSection>
    {/if}

    {#if studio.runtimeSaved}
      <InspectorSection title="Last runtime save" collapsible open={false}>
        <div class="meta mono">{studio.runtimeSaved.runtimePath}</div>
        <div class="meta mono">{studio.runtimeSaved.manifestPath}</div>
        <div class="meta">Manifest updated: {studio.runtimeSaved.manifestUpdated ? 'yes' : 'no'}</div>
      </InspectorSection>
    {/if}
  </aside>
</div>

<style>
  .grid2 { display: grid; grid-template-columns: 1fr 1fr; gap: 10px; }
  .grid3 { display: grid; grid-template-columns: repeat(3, minmax(0, 1fr)); gap: 10px; }
  .holdrow { grid-template-columns: 140px minmax(0, 1fr) auto; }
  .holdadd { display: grid; grid-template-columns: 1fr 1.4fr auto; gap: 8px; align-items: end; }
  .kv { min-height: 78px; padding: 8px 10px; resize: vertical; font-size: 12px; line-height: 1.5; }
  .patbox { min-height: 220px; padding: 10px 12px; resize: vertical; font-size: 12px; line-height: 1.55; }
  .errline { padding: 8px 10px; border: 1px solid var(--bad); border-radius: var(--radius); color: var(--bad); font-size: 12px; }
  .pitem { padding: 10px 12px; border-bottom: 1px solid var(--rule); display: flex; flex-direction: column; gap: 4px; }
  .pitem:last-child { border-bottom: 0; }
  .hexpair { display: flex; flex-direction: column; gap: 2px; font-size: 11px; color: var(--ink2); }
  .cp-kv { display: grid; grid-template-columns: auto 1fr; gap: 6px 16px; font-size: 13px; margin: 0; }
  .cp-kv dt { color: var(--ink2); }
  .cp-kv dd { margin: 0; text-align: right; }
</style>
