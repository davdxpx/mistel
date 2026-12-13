<script lang="ts">
  import { onMount } from 'svelte';
  import Button from '../../components/Button.svelte';
  import Field from '../../components/Field.svelte';
  import InspectorSection from '../../components/InspectorSection.svelte';
  import State from '../../components/State.svelte';
  import TableHead from '../../components/TableHead.svelte';
  import type { Fit } from '../../components/FitCell.svelte';
  import { inTauri } from '$lib/status.svelte';
  import { toasts } from '$lib/toasts.svelte';
  import {
    delegationRoleBadge,
    extractVerifyDetails,
    formatVerifyMarkdown,
    impactLabel,
    signatureBadge,
    trustBadge,
  } from '$lib/studio/model';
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
    native_screen_fill: {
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
    anchors: {
      tier: 'Yellow',
      fit: 'warn',
      label: 'Runtime anchors (profile/anchors.toml)',
      detail: 'Named hook sites that runtime extensions and companions bind to.',
    },
    typed_patches: {
      tier: 'Orange',
      fit: 'bad',
      label: 'Typed executable patches',
      detail: 'Structured patch-ops/1 rules verified by expect bytes before applying.',
    },
    raw_code_cuts: {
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

  let showTrustOptions = $state(false);
  let dragOver = $state(false);

  const ARCHIVE_RE = /\.(pnk|mnmf|mncf)$/i;

  function handleDroppedPaths(paths: string[]) {
    const match = paths.find((p) => ARCHIVE_RE.test(p.trim()));
    if (match) {
      studio.verifyPath = match.trim();
      void studio.verify();
    } else if (paths.length > 0) {
      toasts.show('Drop a .pnk, .mnmf, or .mncf archive to verify', 'warn');
    }
  }

  function decodeFileUri(uri: string): string | null {
    const clean = uri.trim();
    if (!clean.toLowerCase().startsWith('file://')) return null;
    try {
      const u = new URL(clean);
      let path = decodeURIComponent(u.pathname);
      if (/^\/[A-Za-z]:/.test(path)) path = path.slice(1);
      return path;
    } catch {
      return null;
    }
  }

  function onDragOver(e: DragEvent) {
    e.preventDefault();
    dragOver = true;
  }

  function onDragLeave(e: DragEvent) {
    if (e.currentTarget === e.target) dragOver = false;
  }

  function onDrop(e: DragEvent) {
    e.preventDefault();
    dragOver = false;
    const dt = e.dataTransfer;
    if (!dt) return;
    const paths: string[] = [];
    for (const f of Array.from(dt.files ?? [])) {
      const nativePath = (f as File & { path?: string }).path;
      if (nativePath) paths.push(nativePath);
    }
    if (paths.length === 0) {
      const uriList = dt.getData('text/uri-list') || dt.getData('text/plain');
      for (const line of uriList.split(/\r?\n/)) {
        const trimmed = line.trim();
        if (!trimmed || trimmed.startsWith('#')) continue;
        const decoded = decodeFileUri(trimmed) ?? trimmed;
        if (ARCHIVE_RE.test(decoded)) paths.push(decoded);
      }
    }
    if (paths.length > 0) {
      handleDroppedPaths(paths);
      return;
    }
    const first = dt.files?.[0];
    if (first) {
      if (ARCHIVE_RE.test(first.name)) {
        toasts.show(`Use Choose file to open ${first.name} (local path unavailable in browser)`, 'info');
      } else {
        toasts.show('Drop a .pnk, .mnmf, or .mncf archive to verify', 'warn');
      }
    }
  }

  onMount(() => {
    if (!inTauri) return;
    let stop: (() => void) | undefined;
    let gone = false;
    import('@tauri-apps/api/webview')
      .then(({ getCurrentWebview }) =>
        getCurrentWebview().onDragDropEvent((e) => {
          const p = e.payload;
          if (p.type === 'enter' || p.type === 'over') dragOver = true;
          else if (p.type === 'leave') dragOver = false;
          else {
            dragOver = false;
            if (p.paths.length) handleDroppedPaths(p.paths);
          }
        }),
      )
      .then((un) => (gone ? un() : (stop = un)))
      .catch(() => {
        // Native webview drag-drop unavailable; HTML5 drop handlers remain active.
      });
    return () => {
      gone = true;
      stop?.();
    };
  });

  async function browseTrust() {
    const p = await pickFile('Optional trusted.toml key list', [{ name: 'TOML trust list', extensions: ['toml'] }]);
    if (p) {
      studio.verifyTrust = p;
      if (studio.verifyPath.trim()) await studio.verify();
    }
  }

  async function browseRootKey() {
    const p = await pickFile('Optional root public key or root config', [
      { name: 'Public key / TOML', extensions: ['pub', 'toml', 'txt'] },
    ]);
    if (p) {
      studio.verifyRootKey = p;
      if (studio.verifyPath.trim()) await studio.verify();
    }
  }

  async function browseRevoked() {
    const p = await pickFile('Optional revocations file', [
      { name: 'Revocations list', extensions: ['toml', 'json', 'txt'] },
    ]);
    if (p) {
      studio.verifyRevoked = p;
      if (studio.verifyPath.trim()) await studio.verify();
    }
  }

  async function copyMarkdown() {
    if (!rep) return;
    const md = formatVerifyMarkdown(rep);
    try {
      await navigator.clipboard.writeText(md);
      toasts.show('Copied verification Markdown', 'ok');
    } catch {
      toasts.show('Clipboard write failed in this context', 'warn');
    }
  }

  const trustOptionsVisible = $derived(
    showTrustOptions ||
      Boolean(studio.verifyRootKey.trim() || studio.verifyRevoked.trim() || studio.verifyDate.trim()),
  );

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
  <section
    class="ks-left"
    class:dragging={dragOver}
    aria-label="Verify archive workspace and drop zone"
    ondragover={onDragOver}
    ondragleave={onDragLeave}
    ondrop={onDrop}
  >
    <div class="ks-bar">
      <span class="h3">{studio.verifyPath ? studio.verifyPath.split(/[\\/]/).pop() : 'Verify kit or mod'}</span>
      <span class="meta">Standalone package, signature, and dump compatibility check</span>
      <span class="push"></span>
      {#if rep}
        <Button class="sm" onclick={() => void copyMarkdown()}>Copy Markdown</Button>
      {/if}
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
          <Field label="Archive path (.pnk, .mnmf, .mncf)" bind:value={studio.verifyPath} mono placeholder="path/to/kit.pnk (or drop file here)" />
          <div class="grid2">
            <Field label="Game dump folder (optional)" bind:value={studio.verifyDump} mono placeholder="exefs + romfs" />
            <Field label="Trusted keys file (optional)" bind:value={studio.verifyTrust} mono placeholder="trusted.toml" />
          </div>
          <div class="ks-line">
            <button
              type="button"
              class="linkbtn meta"
              aria-expanded={trustOptionsVisible}
              onclick={() => (showTrustOptions = !showTrustOptions)}
            >
              {trustOptionsVisible
                ? 'Hide delegation & revocation options'
                : 'Delegation & revocation options (root key, revoked, date)'}
            </button>
          </div>
          {#if trustOptionsVisible}
            <div class="grid2">
              <div class="ks-pick">
                <Field
                  label="Root public key (hex/base64 or .pub/.toml)"
                  bind:value={studio.verifyRootKey}
                  mono
                  placeholder="hex/base64 or path/to/root.pub"
                />
                <Button class="sm" onclick={browseRootKey}>Browse</Button>
              </div>
              <div class="ks-pick">
                <Field
                  label="Revocations file (optional)"
                  bind:value={studio.verifyRevoked}
                  mono
                  placeholder="revoked.toml"
                />
                <Button class="sm" onclick={browseRevoked}>Browse</Button>
              </div>
            </div>
            <div class="grid2">
              <Field
                label="Check date (optional, YYYY-MM-DD)"
                bind:value={studio.verifyDate}
                mono
                placeholder="YYYY-MM-DD"
              />
            </div>
          {/if}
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

        {#if det.signature && (det.signature.certificate?.present || det.signature.delegatedByRoot)}
          {@const cert = det.signature.certificate}
          {@const role = det.signature.delegationRole ?? cert?.role ?? null}
          {@const rb = delegationRoleBadge(role)}
          {@const chainBad = Boolean(cert?.revoked || cert?.dateValid === false || (cert?.errors?.length ?? 0) > 0)}
          {@const chainFit: Fit = chainBad ? 'bad' : cert?.rootTrusted === false ? 'warn' : 'ok'}
          <div class="ks-box">
            <div class="ks-bh">
              <span class="h3">Delegated Certificate (kit.cert)</span>
              <span class="push"></span>
              <State fit={badgeFit(rb.tone)}>{rb.label}</State>
              <State fit={chainFit}>
                {cert?.revoked
                  ? 'Revoked'
                  : cert?.errors?.length
                    ? 'Invalid chain'
                    : cert?.dateValid === false
                      ? 'Expired or not yet valid'
                      : cert?.rootTrusted === true
                        ? 'Root-trusted'
                        : cert?.rootTrusted === false
                          ? 'Untrusted root'
                          : 'Root-delegated'}
              </State>
            </div>
            <div class="ks-pad">
              <div class="idgrid">
                <div>
                  <span class="meta">Delegated key ID</span>
                  <div class="mono">{cert?.delegatedKeyId ?? (det.signature.keyIds.join(', ') || 'none')}</div>
                </div>
                <div>
                  <span class="meta">Root key ID</span>
                  <div class="mono">{cert?.signedByRootKeyId ?? det.signature.delegatedByRoot ?? 'none'}</div>
                </div>
                <div>
                  <span class="meta">Validity window</span>
                  <div class="mono">
                    {#if cert?.validFrom || cert?.expiresAt}
                      {cert?.validFrom ?? '..'} to {cert?.expiresAt ?? '..'}
                    {:else}
                      unbounded
                    {/if}
                  </div>
                </div>
                <div>
                  <span class="meta">Title ID scope</span>
                  <div class="mono">{cert?.scopeTitleIds.length ? cert.scopeTitleIds.join(', ') : 'All titles'}</div>
                </div>
              </div>
              <div class="ks-line meta mono">
                <span>Revoked: <strong class={cert?.revoked ? 'bad' : 'ok'}>{cert?.revoked ? 'yes' : 'no'}</strong></span>
                {#if cert && cert.dateValid !== null}
                  <span>
                    | Date check: <strong class={cert.dateValid ? 'ok' : 'bad'}>{cert.dateValid ? 'valid' : 'invalid'}</strong>{cert.validAtDate ? ` (${cert.validAtDate})` : ''}
                  </span>
                {/if}
                {#if cert?.format}
                  <span>| Format: {cert.format}</span>
                {/if}
              </div>
              {#if cert?.errors.length}
                {#each cert.errors as err, idx (`cert-err-${idx}`)}
                  <div class="errline">{err}</div>
                {/each}
              {/if}
            </div>
          </div>
        {/if}

        {#if det.abi || det.runtime}
          <div class="ks-box">
            <div class="ks-bh">
              <span class="h3">Engine ABI and runtime policy</span>
              <span class="meta push">Engine baseline contract</span>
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
  .linkbtn { border: 0; background: none; padding: 0; cursor: pointer; text-decoration: underline; }
  .ks-left.dragging { background: var(--sel); outline: 2px dashed var(--ink); outline-offset: -4px; }
</style>
