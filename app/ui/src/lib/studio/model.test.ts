import { describe, expect, it } from 'vitest';
import {
  buildRecipeDraftPreview,
  conflictSummary,
  diffEditedEntries,
  exportableTargets,
  extractExportModules,
  extractVerifyDetails,
  filterEntries,
  formatArtifactKind,
  formatBytes,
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
        modules: [{ name: 'profile', declaredSha256: 'aa', computedSha256: 'aa', impact: 'code', fileCount: 2, status: 'ok' }],
        compat: { present: true, format: 'pnk-compat/1', status: 'playable', confidence: 'device-verified', testedVersions: ['1.0.0'], recommendedVersion: '1.0.0', summary: 'Good', features: {}, deviceReportCount: 1, knownIssueCount: 0 },
        signature: { present: false, status: 'unsigned', signers: [], keyIds: [] },
        game: { platform: 'switch', engine: 'ue4', programId: '0100000000ABC000' },
      },
      warnings: [],
      errors: [],
    };
    const parsed = extractVerifyDetails(verify);
    expect(parsed.modules).toHaveLength(1);
    expect(parsed.compat?.status).toBe('playable');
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
