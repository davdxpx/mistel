<script lang="ts">
  import { onMount } from 'svelte';
  import Button from '../../components/Button.svelte';
  import Field from '../../components/Field.svelte';
  import InspectorSection from '../../components/InspectorSection.svelte';
  import State from '../../components/State.svelte';
  import type { Fit } from '../../components/FitCell.svelte';
  import { tauriSettings, type KeyRow } from '$lib/settings/api';
  import { openSettings, settingsStore } from '$lib/settings/store.svelte';
  import { signable } from '$lib/settings/model';
  import { inTauri, status } from '$lib/status.svelte';
  import {
    CAPABILITY_WORDS,
    delegationRoleBadge,
    exportChecks,
    extractExportModules,
    extractVerifyDetails,
    formatBytes,
    GATE_ORDER,
    GATE_WORDS,
    groupByGate,
    impactLabel,
    joinPath,
    kitTierOf,
    type KitTier,
  } from '$lib/studio/model';
  import { studio } from '$lib/studio/store.svelte';
  import { workspace } from '$lib/workspace.svelte';
  import { pickFile, pickSave } from './pick';

  /**
   * Step 5: export and sign. What changed by module and what it costs players, the key to sign with, the checks that
   * gate the export, and the Capability Sheet players will see.
   */
  let keys = $state<KeyRow[]>([]);
  let notes = $state('');
  const report = $derived(studio.exportReport);
  const signing = $derived(studio.exportKeyId.trim() !== '');
  const checks = $derived(exportChecks({ report, problem: studio.problems.export ?? null, signing }));
  const modules = $derived(report ? extractExportModules(report) : []);
  const diff = $derived(studio.diffReport);
  const verify = $derived(studio.verifyReport);
  const details = $derived(verify ? extractVerifyDetails(verify) : null);
  const cert = $derived(studio.exportCertInfo);
  const certKeyMatches = $derived(!cert || !cert.delegatedKeyId || cert.delegatedKeyId === studio.exportKeyId.trim());
  const certScopeMatches = $derived(
    !cert ||
      cert.scopeTitleIds.length === 0 ||
      !studio.activeProject?.titleId ||
      cert.scopeTitleIds.some((t) => t.toLowerCase() === studio.activeProject!.titleId.toLowerCase()),
  );
  const certValid = $derived(
    Boolean(
      signing &&
        cert &&
        cert.present &&
        !cert.revoked &&
        cert.dateValid !== false &&
        cert.errors.length === 0 &&
        cert.rootTrusted === true &&
        certKeyMatches &&
        certScopeMatches,
    ),
  );
  const certTier = $derived<KitTier>(
    !signing
      ? 'local'
      : certValid && (cert?.role === 'official_catalog' || cert?.role === 'trusted_ci')
        ? 'official'
        : 'trusted',
  );
  const tier = $derived<KitTier>(
    signing && certValid
      ? certTier
      : report?.verifyReport
        ? kitTierOf(report.verifyReport.trustTier)
        : verify
          ? kitTierOf(verify.trustTier)
          : certTier,
  );
  const caps = $derived(report?.verifyReport.capabilities ?? verify?.capabilities ?? {});
  const gates = $derived(groupByGate(caps, tier));
  const name = $derived(studio.activeProject?.name ?? report?.verifyReport.identity.name ?? 'This kit');
  const version = $derived(studio.activeProject?.version ?? report?.verifyReport.identity.version ?? '');

  onMount(() => {
    if (!inTauri) return;
    void tauriSettings
      .keys()
      .then((rows) => {
        keys = rows.filter(signable);
        if (!studio.exportKeyId && status.signingKeyId && keys.some((k) => k.key_id === status.signingKeyId)) {
          studio.exportKeyId = status.signingKeyId;
        }
      })
      .catch(() => (keys = []));
    if (!studio.exportOutput && studio.activeProject) {
      const parent = studio.activeProject.projectDir.replace(/[\\/][^\\/]+$/, '');
      const base = studio.activeProject.id.split('/').pop() ?? 'kit';
      studio.exportOutput = joinPath(parent, `${base}-${studio.activeProject.version}.pnk`);
    }
  });

  function pickExportKey(keyId: string) {
    studio.exportKeyId = keyId;
    settingsStore.chooseSigningKey(keyId || null);
  }

  async function saveAs() {
    const p = await pickSave('Save the kit', studio.exportOutput || 'kit.pnk', [{ name: 'Peanuts Native Kit', extensions: ['pnk'] }]);
    if (p) studio.exportOutput = p;
  }

  async function compareWith() {
    const p = await pickFile('The kit version players have now', [{ name: 'Peanuts Native Kit', extensions: ['pnk'] }]);
    if (!p) return;
    studio.diffOldPath = p;
    studio.diffNewPath = report?.written ? report.outputPath : studio.diffNewPath;
    if (studio.diffNewPath) await studio.diff();
  }

  async function verifyKit() {
    const p = report?.written ? report.outputPath : await pickFile('A .pnk kit to verify', [{ name: 'Peanuts Native Kit', extensions: ['pnk'] }]);
    if (!p) return;
    studio.verifyPath = p;
    await studio.verify();
  }

  async function attachCert() {
    const p = await pickFile('Attach delegation certificate (kit.cert)', [
      { name: 'Delegation Certificate', extensions: ['cert', 'toml', 'json'] },
    ]);
    if (!p) return;
    studio.exportCertPath = p;
    await studio.inspectExportCert();
  }

  function badgeFit(tone: string): Fit {
    if (tone === 'ok') return 'ok';
    if (tone === 'warn') return 'warn';
    if (tone === 'bad') return 'bad';
    return 'off';
  }

  function checkIcon(state: string): string {
    return state === 'ok' ? 'ok' : state === 'fail' ? 'bad' : 'off';
  }
</script>

<div class="ks-work">
  <section class="ks-left">
    <div class="ks-pad">
      {#if report}
        <div class="done">
          <State fit={report.verifyReport.ok ? 'ok' : 'bad'}>
            {report.written ? `Written to ${report.outputPath}, ${report.signed ? 'signed' : 'unsigned'}` : 'Check passed, nothing written'}
          </State>
          <span class="note">{formatBytes(report.archiveBytes)}, {report.entryCount} entries, self-verified{report.details?.signingPreview ? '; the check did not open the key' : ''}.</span>
          {#if report.written}
            <div class="ks-line">
              <Button variant="pri" class="sm" onclick={() => studio.sendArtifactToLab(report.outputPath)}>Test in Device Lab</Button>
              <Button class="sm" onclick={verifyKit}>Verify this kit</Button>
            </div>
          {/if}
        </div>
      {/if}

      <label class="f">What changed, in the words players read<textarea class="fld ks-textarea" bind:value={notes} placeholder="Smoother first play: new prewarm seeds for 20:9."></textarea></label>

      <div class="ks-box">
        <div class="ks-bh">
          <span class="h3">{diff ? `Since ${diff.oldVersion}, by module` : 'Since the version players have'}</span>
          {#if diff}<span class="meta push">{diff.changes.length} changed</span>{/if}
          <Button class="sm {diff ? '' : 'push'}" onclick={compareWith}>{diff ? 'Compare with another' : 'Compare with a kit'}</Button>
        </div>
        {#if diff}
          {#each diff.changes as c (c.module + c.kind)}
            {@const il = impactLabel(c.impact)}
            <div class="ks-bl" style="grid-template-columns:90px 1fr 200px 110px">
              <span class="st {c.kind === 'removed' ? 'bad' : 'ok'}">{c.kind}</span>
              <span class="mono">{c.module}</span>
              <span class="ks-hash">{(c.oldSha256 ?? '-').slice(0, 8)} to {(c.newSha256 ?? '-').slice(0, 8)}</span>
              <State fit={il.tone === 'bad' ? 'bad' : il.tone === 'warn' ? 'warn' : il.tone === 'ok' ? 'ok' : 'off'}>{c.impact}</State>
            </div>
          {:else}
            <div class="ks-bn">No module changed.</div>
          {/each}
          <div class="ks-bn">Players' devices: <b>{impactLabel(diff.impact).label}</b>. {impactLabel(diff.impact).summary}. Display rules count as code only when [resolution] or [camera] changed.</div>
        {:else}
          <div class="ks-bn">Compare with the kit players have now to see what their devices redo: seeds swap in place, content takes seconds, only code asks for an Update pack.</div>
        {/if}
      </div>

      <div class="ks-box">
        <div class="ks-bh"><span class="h3">Sign with</span><button type="button" class="link push meta" onclick={() => { openSettings('keys'); workspace.go('settings'); }}>Manage keys</button></div>
        <label class="ks-bl" style="grid-template-columns:20px 1fr auto;cursor:pointer">
          <input class="chkin" type="radio" name="signkey" checked={!signing} onchange={() => pickExportKey('')} />
          <span style="font-weight:500">Unsigned</span><span class="meta">for your own tests</span>
        </label>
        {#each keys as k (k.key_id)}
          <label class="ks-bl" style="grid-template-columns:20px 1fr auto;cursor:pointer">
            <input class="chkin" type="radio" name="signkey" checked={studio.exportKeyId === k.key_id} onchange={() => pickExportKey(k.key_id)} />
            <span style="font-weight:500">{k.name}{k.state === 'handing-over' ? ', handing over' : ''}</span><span class="ks-hash">ed25519 {k.key_id.slice(0, 4)}...{k.key_id.slice(-4)}</span>
          </label>
        {/each}
        {#if signing}
          <div class="certbox">
            <div class="ks-pick">
              <Field label="Delegation certificate (kit.cert, optional)" mono bind:value={studio.exportCertPath} placeholder="path/to/kit.cert" />
              <Button class="sm" disabled={studio.exportCertBusy} onclick={attachCert}>Attach kit.cert</Button>
              {#if studio.exportCertPath.trim()}
                <Button class="sm" disabled={studio.exportCertBusy} onclick={() => void studio.inspectExportCert()}>
                  {studio.exportCertBusy ? 'Checking' : 'Validate'}
                </Button>
                <Button class="sm" onclick={() => studio.clearExportCert()}>Clear</Button>
              {/if}
            </div>
            {#if studio.exportCertError}
              <div class="errline">{studio.exportCertError}</div>
            {:else if cert}
              {@const rb = delegationRoleBadge(cert.role)}
              <div class="ks-line">
                <State fit={certValid ? 'ok' : !certKeyMatches || !certScopeMatches || cert.revoked || cert.dateValid === false || cert.errors.length > 0 ? 'bad' : 'warn'}>
                  {certValid
                    ? 'Valid root-delegated cert'
                    : cert.revoked
                      ? 'Certificate revoked'
                      : cert.dateValid === false
                        ? 'Expired / not yet valid'
                        : !certKeyMatches
                          ? 'Key mismatch'
                          : !certScopeMatches
                            ? 'Title ID outside scope'
                            : cert.rootTrusted === false
                              ? 'Root key not trusted'
                              : cert.errors.length > 0
                                ? 'Certificate invalid'
                                : 'Root trust unverified'}
                </State>
                <State fit={badgeFit(rb.tone)}>{rb.label}</State>
                {#if cert.validFrom || cert.expiresAt}
                  <span class="meta mono">{cert.validFrom ?? '..'} to {cert.expiresAt ?? '..'}</span>
                {/if}
                <span class="meta mono">Scope: {cert.scopeTitleIds.length ? cert.scopeTitleIds.join(', ') : 'All titles'}</span>
              </div>
              {#if !certKeyMatches}
                <div class="warnline">
                  Certificate delegates key <span class="mono">{cert.delegatedKeyId}</span>, which does not match selected signing key <span class="mono">{studio.exportKeyId}</span>.
                </div>
              {/if}
              {#if !certScopeMatches}
                <div class="warnline">
                  Certificate scope ({cert.scopeTitleIds.join(', ')}) does not include this project ({studio.activeProject?.titleId}).
                </div>
              {/if}
              {#if cert.errors.length > 0}
                {#each cert.errors as err, idx (`exp-cert-err-${idx}`)}
                  <div class="errline">{err}</div>
                {/each}
              {/if}
            {/if}
          </div>
        {/if}
        <div class="ks-bn">
          {#if !signing}
            An unsigned kit asks players to allow every notice one by one.
          {:else if certValid && tier === 'official'}
            Valid Official Catalog delegation certificate attached. Players see Official; Check never opens the key.
          {:else if certValid}
            Valid root-delegated certificate attached. Players who trust the root key see Trusted Creator; Check never opens the key.
          {:else}
            Players who trust this key see Trusted Creator; everyone else sees Local, unsigned. Signing asks once per session; Check never opens the key.
          {/if}
        </div>
      </div>

      <div class="ks-pick"><Field label="Save the kit to" mono bind:value={studio.exportOutput} /><Button onclick={saveAs}>Save as</Button></div>
    </div>
  </section>

  <aside class="ks-insp">
    <InspectorSection title="Checks before export">
      {#each checks as c (c.id)}
        <div class="ks-checkline">
          <svg width="16" height="16" viewBox="0 0 16 16" aria-hidden="true">
            <rect width="16" height="16" rx="3" class="ck {checkIcon(c.state)}" />
            {#if c.state === 'ok'}<path d="M4.5 8.2l2.3 2.2 4.7-4.8" stroke="#ffffff" stroke-width="1.8" fill="none" />{:else if c.state === 'fail'}<path d="M5 5l6 6M11 5l-6 6" stroke="#ffffff" stroke-width="1.8" />{/if}
          </svg>
          <span style="flex:1">{c.label}</span>
        </div>
      {/each}
      <span class="note">Check builds and verifies the kit in memory. A failed check stops the export and names the file.</span>
    </InspectorSection>

    <InspectorSection title="What players see in Peanuts Native">
      <div class="ks-preview">
        <span style="font-weight:700">{name} build kit {version}</span>
        {#if notes.trim()}<span class="note">{notes}</span>{/if}
        {#each GATE_ORDER.filter((g) => g !== 'not_requested') as g (g)}
          {#if gates[g].length}
            <div class="ks-checkline" style="margin-top:5px"><i class="sq {GATE_WORDS[g].tone === 'mute' ? 'off' : GATE_WORDS[g].tone}"></i><span style="font-weight:600;font-size:13px">{GATE_WORDS[g].title}</span><span class="mono meta" style="font-size:12px">{g}</span></div>
            {#each gates[g] as cap (cap)}<span style="font-size:13px;padding-left:19px">{CAPABILITY_WORDS[cap]}</span>{/each}
          {/if}
        {/each}
        {#if gates.not_requested.length}<span class="mono meta" style="font-size:12px;margin-top:4px">not_requested: {gates.not_requested.join(', ')}</span>{/if}
      </div>
      <span class="note">As a player who {tier === 'official' ? 'gets an official kit' : tier === 'trusted' ? (certValid ? 'trusts the root-delegated certificate' : 'trusts your key') : 'imports it unsigned'}. Gates as in pnk-java TrustEvaluator.</span>
    </InspectorSection>

    {#if modules.length}
      <InspectorSection title="Archive" meta={report ? `${report.entryCount} entries` : ''}>
        <div class="ks-box">
          {#each modules as m (m.name)}
            <div class="ks-bl" style="grid-template-columns:90px 1fr auto;padding:6px 14px"><span class="mono">{m.name}</span><span class="ks-hash">{m.sha256.slice(0, 16)}...{m.codeSha256 ? ', code part' : ''}</span><span class="meta">{m.impact}</span></div>
          {/each}
        </div>
        <span class="meta">kit.toml first{report?.signed ? ', kit.sig second,' : ''} stored; display carries code_sha256 when it has [resolution] or [camera], and profile carries code_sha256 when runtime.toml is present.</span>
      </InspectorSection>
    {/if}

    {#if verify && details}
      <InspectorSection title="Verified kit" meta={verify.ok ? 'valid' : 'not valid'}>
        <dl class="kv">
          <dt>Trust</dt><dd class="ks-mono13">{verify.trustTier}</dd>
          <dt>Signature</dt><dd class="ks-mono13">{details.signature?.status ?? 'unsigned'}</dd>
          {#if details.abi?.engineBaseline !== null && details.abi?.engineBaseline !== undefined}
            <dt>Engine baseline</dt><dd class="ks-mono13">epoch {details.abi.engineBaseline}{details.abi.engineHolds.length ? `, ${details.abi.engineHolds.length} hold` : ''}</dd>
          {/if}
          {#if details.runtime?.hasRuntimeConfig}
            <dt>Runtime</dt><dd class="ks-mono13">{details.runtime.preset ?? details.runtime.engineFamily ?? 'pnk-runtime/1'}{details.runtime.driverOverrideBackends.length ? ` (${details.runtime.driverOverrideBackends.join(', ')})` : ''}</dd>
          {/if}
          {#if details.buildResolution}<dt>Your dump</dt><dd class="ks-mono13">{details.buildResolution.version ?? 'unlisted'}, {details.buildResolution.matchKind}</dd>{/if}
        </dl>
        {#each verify.errors as e, i (i)}<span class="note bad">{e}</span>{/each}
      </InspectorSection>
    {/if}
  </aside>
</div>

<style>
  .done { display: flex; flex-direction: column; gap: 6px; padding: 12px 14px; border: 1px solid var(--okline); background: var(--okbg); border-radius: var(--radius); }
  .chkin { width: 16px; height: 16px; accent-color: #171a12; margin: 0; }
  .link { border: 0; background: none; padding: 0; cursor: pointer; text-decoration: underline; }
  .ck.ok { fill: var(--cell-ok); }
  .ck.bad { fill: var(--cell-bad); }
  .ck.off { fill: var(--cell-off); }
  .bad { color: var(--bad); }
  .certbox { padding: 10px 14px; border-bottom: 1px solid var(--rule); display: flex; flex-direction: column; gap: 8px; background: var(--wash); }
  .errline { padding: 8px 10px; border: 1px solid var(--bad); border-radius: var(--radius); color: var(--bad); font-size: 12px; }
  .warnline { padding: 8px 10px; border: 1px solid var(--warn); border-radius: var(--radius); color: var(--warn); font-size: 12px; }
</style>
