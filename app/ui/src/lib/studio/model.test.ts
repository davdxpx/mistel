import { describe, expect, it } from 'vitest';
import {
  buildRecipeDraftPreview,
  conflictSummary,
  delegationRoleBadge,
  diffEditedEntries,
  exportableTargets,
  extractExportModules,
  extractVerifyDetails,
  filterEntries,
  formatArtifactKind,
  formatBytes,
  formatVerifyMarkdown,
  impactLabel,
  inferRecipeKind,
  joinPath,
  kitTargets,
  labTargetLabel,
  labTargetTone,
  normalizeInsetsInput,
  parseFeaturesInput,
  parseSmokeSeconds,
  signatureBadge,
  suggestedTargetString,
  targetDisplayLabel,
  trustBadge,
  validationHeadline,
  deviceReportDraft,
  exportChecks,
  gateFor,
  groupByGate,
  INSET_PRESETS,
  insetsFromText,
  insetsToText,
  KIT_RECIPE_LAYERS,
  kitTierOf,
  passDelta,
} from './model';
import type {
  ContentListReport,
  ContentMergeReport,
  LabTarget,
  TargetInfo,
  TargetValidation,
  UniversalExportReport,
  UniversalVerifyReport,
} from './types';

describe('studio model helpers', () => {
  it('maps trust tiers and signature statuses to calm labels and tones', () => {
    expect(trustBadge('official')).toEqual({ label: 'Official', tone: 'ok' });
    expect(trustBadge('trusted_creator')).toEqual({ label: 'Trusted Creator', tone: 'ok' });
    expect(trustBadge('local_unsigned')).toEqual({ label: 'Local or Unsigned', tone: 'warn' });
    expect(trustBadge('invalid')).toEqual({ label: 'Invalid', tone: 'bad' });
    expect(trustBadge('revoked')).toEqual({ label: 'Revoked', tone: 'bad' });

    expect(signatureBadge('verified')).toEqual({ label: 'Verified signature', tone: 'ok' });
    expect(signatureBadge('unsigned')).toEqual({ label: 'Unsigned', tone: 'warn' });
    expect(signatureBadge('unknown-key')).toEqual({ label: 'Signed by unknown key', tone: 'warn' });
    expect(signatureBadge('revoked')).toEqual({ label: 'Revoked key', tone: 'bad' });

    expect(delegationRoleBadge('official_catalog')).toEqual({ label: 'Official Catalog', tone: 'ok' });
    expect(delegationRoleBadge('trusted_ci')).toEqual({ label: 'Trusted CI', tone: 'ok' });
    expect(delegationRoleBadge('maintainer')).toEqual({ label: 'Maintainer', tone: 'ok' });
    expect(delegationRoleBadge('custom_role')).toEqual({ label: 'custom_role', tone: 'warn' });
    expect(delegationRoleBadge(null)).toEqual({ label: 'Unknown role', tone: 'mute' });
  });

  it('maps granular update impacts', () => {
    expect(impactLabel('none').tone).toBe('mute');
    expect(impactLabel('meta').label).toBe('Metadata');
    expect(impactLabel('play').label).toBe('Play');
    expect(impactLabel('play').summary).not.toContain('display layout');
    expect(impactLabel('content').tone).toBe('warn');
    expect(impactLabel('content').summary).toContain('display rules');
    expect(impactLabel('shaders').tone).toBe('warn');
    expect(impactLabel('code').tone).toBe('bad');
  });

  it('formats and filters targets dynamically without hardcoding Peanuts', () => {
    const targets: TargetInfo[] = [
      { id: 'peanuts', name: 'Peanuts Native Kit', extension: 'pnk', domain: 'kit', description: 'pnk/1', canExport: true, canVerify: true },
      { id: 'mnmf', name: 'Mistel Native Mod Format', extension: 'mnmf', domain: 'mod', description: 'mnmf/1', canExport: true, canVerify: true },
      { id: 'mncf', name: 'Mistel Native Cheat Format', extension: 'mncf', domain: 'cheat', description: 'mncf/1', canExport: false, canVerify: true },
    ];
    expect(exportableTargets(targets).map((t) => t.id)).toEqual(['peanuts', 'mnmf']);
    expect(kitTargets(targets).map((t) => t.id)).toEqual(['peanuts']);
    expect(targetDisplayLabel(targets[0])).toBe('Peanuts Native Kit (.pnk)');
    expect(targetDisplayLabel(targets[1])).toBe('Mistel Native Mod Format (.mnmf)');
    expect(formatArtifactKind('mnmf')).toBe('.mnmf');
  });

  it('summarizes content merge conflicts and feature flags', () => {
    const clean: ContentMergeReport = {
      ok: true,
      format: 'msbt',
      wasYaz0: true,
      inputSha256: 'a',
      outputSha256: 'b',
      changed: true,
      appliedRecipes: [{ id: 'r1', source: 'a.toml', layer: 'kit_content', kind: 'msbt', target: 'Common.msbt', entryCount: 2 }],
      skippedRecipes: [],
      diffs: [
        { target: 'Common.msbt', key: '1042', recipeId: 'r1', before: 'Old', after: 'New' },
        { target: 'Common.msbt', key: '1043', recipeId: 'r1', before: 'Old2', after: 'New2' },
      ],
      conflicts: [],
      warnings: [],
    };
    expect(conflictSummary(clean)).toEqual({
      hasConflicts: false,
      count: 0,
      tone: 'ok',
      text: 'Conflict-free (2 changes)',
    });

    const conflicted: ContentMergeReport = {
      ...clean,
      conflicts: [
        { target: 'Common.msbt', key: '1042', winnerRecipeId: 'r2', loserRecipeId: 'r1', previousValue: 'A', newValue: 'B' },
      ],
    };
    expect(conflictSummary(conflicted)).toEqual({
      hasConflicts: true,
      count: 1,
      tone: 'warn',
      text: '1 key conflict detected',
    });

    expect(parseFeaturesInput(' custom_hud, peanuts_online ; extra ', ['peanuts_online'])).toEqual([
      'peanuts_online',
      'custom_hud',
      'extra',
    ]);
    expect(normalizeInsetsInput('  ')).toBeNull();
    expect(normalizeInsetsInput(' 0.02,0,0.02,0 ')).toBe('0.02,0,0.02,0');
    expect(formatBytes(512)).toBe('512 B');
    expect(formatBytes(2048)).toBe('2.0 KiB');
  });

  it('extracts verify and export details safely across formats', () => {
    const verify: UniversalVerifyReport = {
      ok: true,
      artifactKind: 'pnk',
      targetId: 'peanuts',
      identity: {
        format: 'pnk/1',
        id: 'example/kit',
        titleId: '0100000000ABC000',
        name: 'Example',
        version: '1.0.0',
        authors: ['tester'],
        license: 'MIT',
        source: null,
        summary: null,
      },
      trustTier: 'local_unsigned',
      capabilities: { typed_patches: true },
      details: {
        modules: [{ name: 'profile', declaredSha256: 'aa', computedSha256: 'aa', impact: 'play', fileCount: 2, status: 'ok' }],
        abi: {
          present: true,
          coreApi: 2,
          minApp: '0.3.0',
          profileSchema: 7,
          shaderChain: 1,
          engineBaseline: 14,
          engineHolds: [{ gate: 'audio_pacing', reason: 'Hold while host tick stabilizes' }],
        },
        compat: {
          present: true,
          format: 'pnk-compat/1',
          status: 'playable',
          confidence: 'device-verified',
          testedVersions: ['1.0.0'],
          recommendedVersion: '1.0.0',
          summary: 'Good',
          features: {},
          deviceReportCount: 1,
          knownIssueCount: 0,
          tempCAvg: 44.8,
          powerWAvg: 5.2,
          ramPeakMb: 1810,
        },
        patches: {
          hasRuntimeConfig: true,
          runtimeEngineFamily: 'ue4',
          runtimePreset: 'ue4_lean_v1',
          driverOverrideBackends: ['turnip'],
          legacyEnvCount: 0,
        },
        signature: { present: false, status: 'unsigned', signers: [], keyIds: [] },
        game: { platform: 'switch', engine: 'ue4', programId: '0100000000ABC000' },
      },
      warnings: [],
      errors: [],
    };
    const parsed = extractVerifyDetails(verify);
    expect(parsed.modules).toHaveLength(1);
    expect(parsed.abi?.engineBaseline).toBe(14);
    expect(parsed.abi?.engineHolds).toHaveLength(1);
    expect(parsed.runtime?.preset).toBe('ue4_lean_v1');
    expect(parsed.runtime?.driverOverrideBackends).toEqual(['turnip']);
    expect(parsed.compat?.status).toBe('playable');
    expect(parsed.compat?.tempCAvg).toBe(44.8);
    expect(parsed.signature?.status).toBe('unsigned');
    expect(parsed.gameEngine).toBe('ue4');

    const exp: UniversalExportReport = {
      ok: true,
      targetId: 'peanuts',
      extension: 'pnk',
      projectFormat: 'mistel-project/1',
      projectDir: 'proj',
      outputPath: 'out.pnk',
      dryRun: true,
      written: false,
      signed: false,
      archiveBytes: 1024,
      entryCount: 4,
      verifyReport: verify,
      details: {
        modules: {
          profile: { sha256: '1122', impact: 'code', fileCount: 2 },
          compat: { sha256: '3344', impact: 'meta', fileCount: 1 },
        },
      },
    };
    expect(extractExportModules(exp).map((m) => m.name)).toEqual(['compat', 'profile']);
  });

  it('extracts delegation certificate details and formats GitHub-ready Markdown without local paths', () => {
    const verify: UniversalVerifyReport = {
      ok: true,
      artifactKind: 'pnk',
      targetId: 'peanuts',
      identity: {
        format: 'pnk/1',
        id: 'peanuts/0100000000abc000',
        titleId: '0100000000ABC000',
        name: 'Example Kit',
        version: '1.2.0',
        authors: ['maintainer'],
        license: 'GPL-3.0-only',
        source: null,
        summary: null,
      },
      trustTier: 'official',
      capabilities: { runtime_tuning: true },
      details: {
        modules: [
          {
            name: 'profile',
            declaredSha256: '11223344556677889900aabbccddeeff',
            computedSha256: '11223344556677889900aabbccddeeff',
            impact: 'play',
            fileCount: 2,
            status: 'ok',
          },
        ],
        abi: {
          present: true,
          coreApi: 2,
          minApp: '0.2.0',
          profileSchema: 7,
          shaderChain: 1,
          engineBaseline: 14,
          engineHolds: [],
        },
        compat: {
          present: true,
          format: 'pnk-compat/1',
          status: 'playable',
          confidence: 'device-verified',
          testedVersions: ['1.2.0'],
          recommendedVersion: '1.2.0',
          summary: 'Solid',
          features: {},
          deviceReportCount: 3,
          knownIssueCount: 0,
          tempCAvg: 43.2,
          tempCPeak: 47.0,
          powerWAvg: 5.1,
          cpuFrameMs: 4.2,
          gpuFrameMs: 8.4,
          ramPeakMb: 1750,
          ramDriftMbPerMin: 0.02,
        },
        signature: {
          present: true,
          status: 'verified',
          signers: ['Catalog Bot'],
          keyIds: ['delkey01'],
          delegatedByRoot: 'rootkey01',
          delegationRole: 'official_catalog',
          certificate: {
            present: true,
            format: 'pnk-cert/1',
            delegatedKeyId: 'delkey01',
            delegatedPubkeyHex: 'abcd',
            role: 'official_catalog',
            scopeTitleIds: ['0100000000ABC000'],
            validFrom: '2026-01-01',
            expiresAt: '2027-01-01',
            signedByRootKeyId: 'rootkey01',
            rootTrusted: true,
            revoked: false,
            dateValid: true,
            validAtDate: '2026-12-13',
            errors: [],
          },
        },
        dumpMatch: {
          dumpPath: 'C:\\Users\\private\\secret_dump\\0100000000ABC000',
          dumpTitleId: '0100000000ABC000',
          titleIdMatches: true,
          dumpMainBuildId: 'A1B2C3D4E5F60718',
          matchedBuildVersion: '1.2.0',
          romfsMarkerFound: true,
        },
        buildResolution: {
          version: '1.2.0',
          buildId: 'A1B2C3D4E5F60718',
          status: 'verified',
          matchKind: 'exact',
          shaderMode: 'base',
          shaderFiles: [],
          seedsIndex: null,
        },
      },
      warnings: [],
      errors: [],
    };

    const det = extractVerifyDetails(verify);
    expect(det.signature?.delegatedByRoot).toBe('rootkey01');
    expect(det.signature?.delegationRole).toBe('official_catalog');
    expect(det.signature?.certificate?.rootTrusted).toBe(true);
    expect(det.signature?.certificate?.scopeTitleIds).toEqual(['0100000000ABC000']);

    const md = formatVerifyMarkdown(verify);
    expect(md).toContain('### Verification: Example Kit v1.2.0 (`.pnk`) — Passed');
    expect(md).toContain('| Trust Tier | Official (`official`) |');
    expect(md).toContain('Official Catalog');
    expect(md).toContain('root: `rootkey01`');
    expect(md).toContain('baseline 14');
    expect(md).toContain('temp 43.2C / 47C peak');
    expect(md).toContain('| `profile` | Play | 2 | ok | `1122334455667788` |');
    expect(md).not.toContain('secret_dump');
    expect(md).not.toContain('C:\\Users');
  });

  it('diffs, filters, infers recipe kind, and builds live recipe draft previews', () => {
    const original = {
      '1000': 'Stock Title',
      '1042': 'Online Play',
      '1043': 'Wireless Play',
    };
    const edited = {
      '1000': 'Stock Title',
      '1042': 'Peanuts Online',
      '1043': 'Peanuts Local',
    };

    expect(diffEditedEntries(original, edited)).toEqual({
      '1042': 'Peanuts Online',
      '1043': 'Peanuts Local',
    });

    const filtered = filterEntries(original, edited, 'peanuts');
    expect(filtered).toEqual([
      { key: '1042', original: 'Online Play', current: 'Peanuts Online', dirty: true },
      { key: '1043', original: 'Wireless Play', current: 'Peanuts Local', dirty: true },
    ]);
    expect(filterEntries(original, edited, '1000')).toEqual([
      { key: '1000', original: 'Stock Title', current: 'Stock Title', dirty: false },
    ]);

    expect(inferRecipeKind('msbt')).toBe('msbt');
    expect(inferRecipeKind('byml')).toBe('byml');
    expect(inferRecipeKind('bgyml')).toBe('byml');
    expect(inferRecipeKind('json')).toBe('json');
    expect(inferRecipeKind('ini')).toBe('ini');
    expect(inferRecipeKind('ue_ini')).toBe('ini');
    expect(inferRecipeKind('szs+sarc')).toBeNull();

    expect(suggestedTargetString('dump/romfs/UI/Message/Common.szs', 'Common.msbt')).toBe(
      'romfs:UI/Message/Common.szs!Common.msbt',
    );
    expect(suggestedTargetString('local/config.json', null)).toBe('config.json');

    const report: ContentListReport = {
      path: 'dump/romfs/UI/Message/Common.szs',
      innerPath: 'Common.msbt',
      format: 'msbt',
      wasYaz0: true,
      endian: 'little',
      sha256: 'a'.repeat(64),
      entryCount: 3,
      entries: original,
      archiveMembers: [],
    };
    const preview = buildRecipeDraftPreview(
      {
        id: 'online-labels',
        layer: 'kit_content',
        when: 'feature:peanuts_online',
        locale: 'de',
        pinExpect: true,
      },
      report,
      edited,
    );
    expect(preview.error).toBeNull();
    expect(preview.changedCount).toBe(2);
    expect(preview.draft?.target).toBe('romfs:UI/Message/Common.szs!Common.msbt');
    expect(preview.draft?.expectSha256).toBe('a'.repeat(64));
    expect(preview.draft?.entries).toEqual({
      '1042': 'Peanuts Online',
      '1043': 'Peanuts Local',
    });
    expect(preview.toml).toContain('format = "mistel-content-patch/1"');
    expect(preview.toml).toContain('when = "feature:peanuts_online"');
    expect(preview.toml).toContain('1042 = { de = "Peanuts Online" }');
  });

  it('joins paths cleanly, clamps smoke seconds, and formats lab targets', () => {
    expect(joinPath('D:\\demo\\proj\\', 'display', 'screen.toml')).toBe('D:\\demo\\proj\\display\\screen.toml');
    expect(joinPath('/work/proj/', '/seeds')).toBe('/work/proj/seeds');
    expect(parseSmokeSeconds('')).toBe(20);
    expect(parseSmokeSeconds('2')).toBe(5);
    expect(parseSmokeSeconds('999')).toBe(120);
    expect(parseSmokeSeconds('45')).toBe(45);

    const readyTarget: LabTarget = {
      id: 'android-adb:SER1:dev.nxnative.android.test.peanuts',
      kind: 'android-adb',
      label: 'AYN Thor (Test)',
      target: 'dev.nxnative.android.test.peanuts',
      serial: 'SER1',
      arch: 'arm64-v8a',
      usable: true,
      reason: null,
      saveIsolation: { envVar: 'DM_SAVE', strategy: 'dm-save-copy', isolated: true, savePathHint: null },
      metadata: {},
    };
    const blockedTarget: LabTarget = { ...readyTarget, usable: false, reason: 'Release build blocked' };
    expect(labTargetLabel(readyTarget)).toBe('AYN Thor (Test) (ADB, arm64-v8a)');
    expect(labTargetTone(readyTarget)).toBe('ok');
    expect(labTargetTone(blockedTarget)).toBe('bad');

    const bareVal: TargetValidation = {
      targetId: 'android-adb:SER1:dev.nxnative.android.test.peanuts',
      kind: 'android-adb',
      allowed: true,
      saveIsolation: readyTarget.saveIsolation,
      note: 'Package allowlisted',
    };
    const devVal: TargetValidation = { ...bareVal, note: 'Verified connected test device serial SER1' };
    expect(validationHeadline(bareVal)).toContain('allowlisted');
    expect(validationHeadline(devVal)).toContain('verified on test device');
  });
});

describe('Kit Studio model: gates, checks, insets, runs', () => {
  it('gates mirror pnk-rust trust.rs for every tier', () => {
    expect(gateFor('raw_code_cuts', 'local')).toBe('opt_in_off_by_default');
    expect(gateFor('raw_code_cuts', 'trusted')).toBe('notice_required');
    expect(gateFor('custom_readers', 'local')).toBe('opt_in_off_by_default');
    expect(gateFor('typed_patches', 'local')).toBe('notice_required');
    expect(gateFor('typed_patches', 'trusted')).toBe('auto_allowed');
    expect(gateFor('native_screen_fill', 'local')).toBe('auto_allowed');
    expect(gateFor('raw_code_cuts', 'official')).toBe('auto_allowed');
    expect(gateFor('raw_code_cuts', 'local', false)).toBe('not_requested');
    expect(kitTierOf('trusted_creator')).toBe('trusted');
    expect(kitTierOf('local_unsigned')).toBe('local');
    const g = groupByGate({ typed_patches: true, content_recipes: true, raw_code_cuts: false }, 'local');
    expect(g.auto_allowed).toEqual(['content_recipes']);
    expect(g.notice_required).toEqual(['typed_patches']);
    expect(g.not_requested).toContain('raw_code_cuts');
  });

  it('checks before export follow the last report and problem', () => {
    const open = exportChecks({ report: null, problem: null, signing: true });
    expect(open.every((c) => c.state === 'open')).toBe(true);
    const problem = { code: 'recipe.unknown_layer', title: '', fix: '', actions: [], severity: 'blocker' as const, step: 'export' as const, detail: '' };
    const failed = exportChecks({ report: null, problem, signing: false });
    expect(failed.find((c) => c.id === 'layers_known')?.state).toBe('fail');
    expect(failed.find((c) => c.id === 'output')?.state).toBe('open');
  });

  it('insets text and sliders agree', () => {
    expect(insetsFromText('0.035,0,0,0')).toEqual({ left: 0.035, top: 0, right: 0, bottom: 0 });
    expect(insetsFromText('')).toEqual({ left: 0, top: 0, right: 0, bottom: 0 });
    expect(insetsFromText('0.9,x')).toEqual({ left: 0.25, top: 0, right: 0, bottom: 0 });
    expect(insetsToText({ left: 0.015, top: 0.02, right: 0.015, bottom: 0.02 })).toBe('0.015,0.02,0.015,0.02');
    expect(INSET_PRESETS.map((p) => p.id)).toEqual(['none', 'punch', 'round']);
  });

  it('compares a shape between runs and drafts a device report', () => {
    const pass = (missing: number, p1: number | null) => ({
      aspect: '20:9', started: true, stopped: true, durationSecs: 20, fpsSamples: [], fpsAvg: 59.6, fpsP1: p1,
      tempCAvg: 45.1, powerWAvg: 5.35, ramPeakMb: 1840, ramDriftMbPerMin: 0.04,
      missingShaders: Array.from({ length: missing }, (_, i) => `s${i}`), errorLines: [], screenshotPath: null, logExcerpt: [],
    });
    expect(passDelta(pass(4, 54.2), pass(0, 56.3))).toEqual({ missingFewer: 4, fpsP1Delta: 2.1 });
    expect(passDelta(undefined, pass(0, 56))).toBeNull();
    const draft = deviceReportDraft({ device: 'Example Handheld', gameVersion: '1.0.2', kitVersion: '1.0.1', pass: pass(2, 54), today: '2026-12-13' });
    expect(draft.status).toBe('playable');
    expect(draft.screenShape).toBe('20:9');
    expect(draft.tempCAvg).toBe(45.1);
    expect(draft.powerWAvg).toBe(5.35);
    expect(draft.ramPeakMb).toBe(1840);
    expect(draft.ramDriftMbPerMin).toBe(0.04);
    expect(draft.notes).toBe('2 shaders built during play');
  });

  it('the target headline trusts checkedOnDevice over the note', () => {
    const base = { targetId: 'x', kind: 'android-adb' as const, allowed: true, saveIsolation: { envVar: 'DM_SAVE', strategy: 'copy', isolated: true, savePathHint: null }, note: 'verified on device' };
    expect(validationHeadline({ ...base, checkedOnDevice: false })).toBe('Target allowlisted (device check runs on push/smoke)');
    expect(validationHeadline({ ...base, checkedOnDevice: true })).toBe('Target verified on test device');
    expect(KIT_RECIPE_LAYERS.map((l) => l.value)).toEqual(['kit_content', 'display']);
  });
});
