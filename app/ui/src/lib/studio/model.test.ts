import { describe, expect, it } from 'vitest';
import {
  conflictSummary,
  exportableTargets,
  extractExportModules,
  extractVerifyDetails,
  formatArtifactKind,
  formatBytes,
  impactLabel,
  normalizeInsetsInput,
  parseFeaturesInput,
  signatureBadge,
  targetDisplayLabel,
  trustBadge,
} from './model';
import type { ContentMergeReport, TargetInfo, UniversalExportReport, UniversalVerifyReport } from './types';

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
    expect(impactLabel('content').tone).toBe('warn');
    expect(impactLabel('shaders').tone).toBe('warn');
    expect(impactLabel('code').tone).toBe('bad');
  });

  it('formats and filters targets dynamically without hardcoding Peanuts', () => {
    const targets: TargetInfo[] = [
      { id: 'peanuts', name: 'Peanuts Native Kit', extension: 'pnk', description: 'pnk/1', canExport: true, canVerify: true },
      { id: 'mnmf', name: 'Mistel Native Mod Format', extension: 'mnmf', description: 'mnmf/1', canExport: true, canVerify: true },
      { id: 'mncf', name: 'Mistel Native Cheat Format', extension: 'mncf', description: 'mncf/1', canExport: false, canVerify: true },
    ];
    expect(exportableTargets(targets).map((t) => t.id)).toEqual(['peanuts', 'mnmf']);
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
});
