<script lang="ts">
  import Button from '../../components/Button.svelte';
  import Field from '../../components/Field.svelte';
  import InspectorSection from '../../components/InspectorSection.svelte';
  import State from '../../components/State.svelte';
  import TableHead from '../../components/TableHead.svelte';
  import type { Fit } from '../../components/FitCell.svelte';
  import { extractVerifyDetails, impactLabel, signatureBadge, trustBadge } from '$lib/studio/model';
  import { studio } from '$lib/studio/store.svelte';
  import { pickFile, pickFolder } from './pick';

  interface CapGateMeta {
    tier: 'Green' | 'Yellow' | 'Orange';
    fit: Fit;
    label: string;
    detail: string;
  }

  const CAPABILITY_META: Record<string, CapGateMeta> = {
    runtime_tuning: {
      tier: 'Green',
      fit: 'ok',
      label: 'Runtime tuning (profile/runtime.toml)',
      detail: 'Typed GPU, memory, and power hints compiled safely into profile.bin.',
    },
    seeds: {
      tier: 'Green',
      fit: 'ok',
      label: 'Shader seeds index',
      detail: 'Declarative cache hints referencing the single native shader chain.',
    },
    custom_screen_fill: {
      tier: 'Green',
      fit: 'ok',
      label: 'Native Screen Fill layout',
      detail: 'Viewport and UI safe-area rules for wider or dual-screen displays.',
    },
    content_recipes: {
      tier: 'Yellow',
      fit: 'warn',
      label: 'Content recipes',
      detail: 'Layered non-destructive edits merged over RomFS files on import.',
    },
    custom_readers: {
      tier: 'Yellow',
      fit: 'warn',
      label: 'Custom readers',
      detail: 'Declarative game-memory or file-format reader definitions.',
    },
    typed_patches: {
      tier: 'Orange',
      fit: 'bad',
      label: 'Typed executable patches',
      detail: 'Structured patch-ops/1 rules verified by expect bytes before applying.',
    },
    raw_cuts: {
      tier: 'Orange',
      fit: 'bad',
      label: 'Raw code cuts',
      detail: 'Direct byte patches verified strictly by offset and expect bytes.',
    },
  };

  function capMeta(key: string): CapGateMeta {
    return (
      CAPABILITY_META[key] ?? {
        tier: 'Yellow',
        fit: 'warn',
        label: key,
        detail: 'Declared capability gate.',
      }
    );
  }

  function badgeFit(tone: string): Fit {
    if (tone === 'ok') return 'ok';
    if (tone === 'warn') return 'warn';
    if (tone === 'bad') return 'bad';
    return 'off';
  }

  function shortHash(h: string | null): string {
    if (!h) return 'none';
    return h.length > 16 ? `${h.slice(0, 12)}...${h.slice(-4)}` : h;
  }

  function fmtMetric(val: number | null | undefined, unit: string): string {
    return val === null || val === undefined ? '--' : `${val}${unit}`;
  }

  async function browseArtifact() {
    const p = await pickFile('Verify a .pnk, .mnmf, or .mncf file', [
      { name: 'Kit or Mod Archive', extensions: ['pnk', 'mnmf', 'mncf'] },
    ]);
    if (p) {
      studio.verifyPath = p;
      await studio.verify();
    }
  }

  async function browseDump() {
    const p = await pickFolder('Optional game dump folder (exefs/ and romfs/)');
    if (p) {
      studio.verifyDump = p;
      if (studio.verifyPath.trim()) await studio.verify();
    }
  }

  async function browseTrust() {
    const p = await pickFile('Optional trusted.toml key list', [{ name: 'TOML trust list', extensions: ['toml'] }]);
    if (p) {
      studio.verifyTrust = p;
      if (studio.verifyPath.trim()) await studio.verify();
    }
  }

  const rep = $derived(studio.verifyReport);
  const det = $derived(rep ? extractVerifyDetails(rep) : null);
  const enabledCaps = $derived(
    rep
      ? Object.entries(rep.capabilities)
          .filter(([, enabled]) => enabled)
          .map(([key]) => ({ key, ...capMeta(key) }))
      : [],
  );
  const MOD_COLS = 'minmax(0,1.2fr) 90px 70px 110px 160px';
</script>

<div class="ks-work">
  <section class="ks-left">
    <div class="ks-bar">
      <span class="h3">{studio.verifyPath ? studio.verifyPath.split(/[\\/]/).pop() : 'Verify kit or mod'}</span>
      <span class="meta">Standalone package, signature, and dump compatibility check</span>
      <span class="push"></span>
      <Button class="sm" onclick={browseArtifact}>Choose file</Button>
      <Button class="sm" onclick={browseDump}>{studio.verifyDump ? 'Change dump' : 'Add dump'}</Button>
      <Button class="sm" onclick={browseTrust}>{studio.verifyTrust ? 'Change trust' : 'Add trust'}</Button>
      <Button
        variant="pri"
        class="sm"
        disabled={studio.verifying || !studio.verifyPath.trim()}
        onclick={() => void studio.verify()}
      >
        {studio.verifying ? 'Verifying' : 'Verify'}
      </Button>
    </div>

    <div class="ks-pad">
      <div class="ks-box">
        <div class="ks-pad">
          <Field label="Archive path (.pnk, .mnmf, .mncf)" bind:value={studio.verifyPath} mono placeholder="path/to/kit.pnk" />
          <div class="grid2">
            <Field label="Game dump folder (optional)" bind:value={studio.verifyDump} mono placeholder="exefs + romfs" />
            <Field label="Trusted keys file (optional)" bind:value={studio.verifyTrust} mono placeholder="trusted.toml" />
          </div>
        </div>
      </div>

      {#if studio.verifyError}
        <div class="errline">{studio.verifyError}</div>
      {/if}

      {#if !rep || !det}
        <div class="ks-empty">
          <span class="h3">Inspect any .pnk, .mnmf, or .mncf archive</span>
          <span class="meta">
            Works without an opened project. Checks container order, module digests, Ed25519 signatures, capability
            gates, engine baselines, and dump Build ID match.
          </span>
        </div>
      {:else}
        {@const tb = trustBadge(rep.trustTier)}
        {@const sb = det.signature ? signatureBadge(det.signature.status) : null}

        <div class="ks-box">
          <div class="ks-bh">
            <State fit={rep.ok ? 'ok' : 'bad'}>{rep.ok ? 'Verification passed' : 'Verification failed'}</State>
            <span class="meta mono">.{rep.artifactKind} via {rep.targetId}</span>
            <span class="push"></span>
            <State fit={badgeFit(tb.tone)}>{tb.label}</State>
            {#if sb}
              <State fit={badgeFit(sb.tone)}>{sb.label}</State>
            {/if}
          </div>
          <div class="ks-pad">
            <div class="idgrid">
              <div><span class="meta">Name</span><div>{rep.identity.name}</div></div>
              <div><span class="meta">ID</span><div class="mono">{rep.identity.id}</div></div>
              <div><span class="meta">Version</span><div class="mono">{rep.identity.version}</div></div>
              <div><span class="meta">Title ID</span><div class="mono">{rep.identity.titleId ?? 'none'}</div></div>
            </div>
            {#if det.signature && (det.signature.signers.length > 0 || det.signature.keyIds.length > 0)}
              <div class="meta mono">
                Signers: {det.signature.signers.join(', ') || 'unnamed'} ({det.signature.keyIds.join(', ')})
              </div>
            {/if}
          </div>
        </div>

        {#if det.abi || det.runtime}
          <div class="ks-box">
            <div class="ks-bh">
              <span class="h3">Engine ABI and runtime policy</span>
              <span class="meta push">Core v2 baseline contract</span>
            </div>
            <div class="ks-pad">
              {#if det.abi}
                <div class="idgrid">
                  <div><span class="meta">Engine baseline</span><div class="mono">{det.abi.engineBaseline ?? 'unset'}</div></div>
                  <div><span class="meta">Core API</span><div class="mono">{det.abi.coreApi ?? '--'}</div></div>
                  <div><span class="meta">Profile schema</span><div class="mono">{det.abi.profileSchema ?? '--'}</div></div>
                  <div><span class="meta">Shader chain</span><div class="mono">{det.abi.shaderChain ?? '--'}</div></div>
                </div>
                {#if det.abi.engineHolds.length > 0}
                  <div class="meta">
                    Holds: {det.abi.engineHolds.map((h) => (h.reason ? `${h.gate} (${h.reason})` : h.gate)).join('; ')}
                  </div>
                {/if}
              {/if}
              {#if det.runtime}
                <div class="idgrid">
                  <div><span class="meta">Runtime family</span><div class="mono">{det.runtime.engineFamily ?? 'unset'}</div></div>
                  <div><span class="meta">Preset</span><div class="mono">{det.runtime.preset ?? 'none'}</div></div>
                  <div>
                    <span class="meta">Driver overrides</span>
                    <div class="mono">{det.runtime.driverOverrideBackends.join(', ') || 'none'}</div>
                  </div>
                  <div><span class="meta">Legacy env flags</span><div class="mono">{det.runtime.legacyEnvCount}</div></div>
                </div>
              {/if}
            </div>
          </div>
        {/if}

        {#if det.compat?.present}
          <div class="ks-box">
            <div class="ks-bh">
              <span class="h3">Compatibility and device telemetry</span>
              <span class="meta push">
                {det.compat.status ?? 'unknown'} ({det.compat.confidence ?? 'unrated'})
              </span>
            </div>
            <div class="ks-pad">
              {#if det.compat.summary}
                <div>{det.compat.summary}</div>
              {/if}
              <div class="ks-mon">
                <div>
                  <span class="meta">Temp avg / peak</span>
                  <div class="v">{fmtMetric(det.compat.tempCAvg, 'C')} / {fmtMetric(det.compat.tempCPeak, 'C')}</div>
                </div>
                <div>
                  <span class="meta">Power / Frame ms</span>
                  <div class="v">{fmtMetric(det.compat.powerWAvg, 'W')}</div>
                  <div class="meta mono">
                    CPU {fmtMetric(det.compat.cpuFrameMs, 'ms')} | GPU {fmtMetric(det.compat.gpuFrameMs, 'ms')}
                  </div>
                </div>
                <div>
                  <span class="meta">RAM peak / drift</span>
                  <div class="v">{fmtMetric(det.compat.ramPeakMb, 'MB')}</div>
                  <div class="meta mono">Drift: {fmtMetric(det.compat.ramDriftMbPerMin, 'MB/min')}</div>
                </div>
              </div>
              <div class="meta mono">
                Reports: {det.compat.deviceReportCount} | Known issues: {det.compat.knownIssueCount}
                {#if det.compat.testedVersions.length > 0}
                  | Tested: {det.compat.testedVersions.join(', ')}
                {/if}
              </div>
            </div>
          </div>
        {/if}

        {#if det.dumpMatch || det.buildResolution}
          <div class="ks-box">
            <div class="ks-bh">
              <span class="h3">Dump match and build resolution</span>
            </div>
            <div class="ks-pad">
              {#if det.dumpMatch}
                <State fit={det.dumpMatch.titleIdMatches === false ? 'bad' : det.dumpMatch.matchedBuildVersion ? 'ok' : 'warn'}>
                  {#if det.dumpMatch.titleIdMatches === false}
                    Title ID mismatch ({det.dumpMatch.dumpTitleId ?? 'unknown'})
                  {:else if det.dumpMatch.matchedBuildVersion}
                    Matched game build {det.dumpMatch.matchedBuildVersion}
                  {:else}
                    Title matches; Build ID unverified ({det.dumpMatch.dumpMainBuildId ?? 'unknown'})
                  {/if}
                </State>
              {/if}
              {#if det.buildResolution}
                <div class="meta mono">
                  Build {det.buildResolution.version ?? '?'} ({det.buildResolution.status}, {det.buildResolution.matchKind})
                  | Shaders: {det.buildResolution.shaderMode}
                </div>
              {/if}
            </div>
          </div>
        {/if}

        {#if det.modules.length > 0}
          <div class="ks-box">
            <div class="ks-bh">
              <span class="h3">Modules</span>
              <span class="meta push">{det.modules.length} module(s)</span>
            </div>
            <TableHead columns={MOD_COLS} labels={['Module', 'Impact', 'Files', 'Status', 'SHA-256']} />
            {#each det.modules as mod (mod.name)}
              {@const imp = impactLabel(mod.impact ?? '')}
              <div class="ks-bl" style="grid-template-columns:{MOD_COLS}">
                <span class="mono">{mod.name}</span>
                <span class="meta">{imp.label}</span>
                <span class="mono">{mod.fileCount}</span>
                <State fit={mod.status === 'ok' ? 'ok' : 'bad'}>{mod.status}</State>
                <span class="mono ks-hash">{shortHash(mod.computedSha256 ?? mod.declaredSha256)}</span>
              </div>
            {/each}
          </div>
        {/if}
      {/if}
    </div>
  </section>

  <aside class="ks-insp">
    <InspectorSection title="Capability sheet" meta={`${enabledCaps.length} active`}>
      {#if !rep}
        <span class="meta">Verify an archive to review its declared capabilities and trust gate risk tiers.</span>
      {:else if enabledCaps.length === 0}
        <State fit="ok">No elevated capabilities declared</State>
      {:else}
        {#each enabledCaps as cap (cap.key)}
          <div class="caprow">
            <div class="ks-line">
              <State fit={cap.fit}>{cap.tier}</State>
              <span class="h3">{cap.label}</span>
            </div>
            <span class="meta">{cap.detail}</span>
          </div>
        {/each}
      {/if}
    </InspectorSection>

    {#if rep}
      <InspectorSection title="Diagnostics" meta={`${rep.errors.length} errors, ${rep.warnings.length} warnings`}>
        {#if rep.errors.length === 0 && rep.warnings.length === 0}
          <span class="meta">No errors or warnings reported.</span>
        {:else}
          {#each rep.errors as err, idx (`err-${idx}`)}
            <div class="errline">{err}</div>
          {/each}
          {#each rep.warnings as warn, idx (`warn-${idx}`)}
            <div class="warnline">{warn}</div>
          {/each}
        {/if}
      </InspectorSection>
    {/if}
  </aside>
</div>

<style>
  .grid2 { display: grid; grid-template-columns: 1fr 1fr; gap: 10px; }
  .idgrid { display: grid; grid-template-columns: repeat(4, minmax(0, 1fr)); gap: 10px; }
  .caprow { padding: 8px 0; border-bottom: 1px solid var(--rule); display: flex; flex-direction: column; gap: 4px; }
  .caprow:last-child { border-bottom: 0; }
  .errline { padding: 8px 10px; border: 1px solid var(--bad); border-radius: var(--radius); color: var(--bad); font-size: 12px; }
  .warnline { padding: 8px 10px; border: 1px solid var(--warn); border-radius: var(--radius); color: var(--warn); font-size: 12px; }
</style>
