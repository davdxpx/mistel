import type {
  ContentMergeReport,
  TargetInfo,
  UniversalExportReport,
  UniversalVerifyReport,
  VerifyBuildResolution,
  VerifyCompatSummary,
  VerifyDumpMatch,
  VerifyFileRow,
  VerifyModuleRow,
  VerifySignatureSummary,
} from './types';

export type BadgeTone = 'ok' | 'warn' | 'bad' | 'mute';

export interface BadgeInfo {
  label: string;
  tone: BadgeTone;
}

export interface ImpactInfo extends BadgeInfo {
  summary: string;
}

export interface ExportModuleDigestRow {
  name: string;
  sha256: string;
  impact: string;
  fileCount: number;
}

export const ASPECT_PRESETS = ['16:9', '16:10', '20:9', '21:9', '4:3', '1:1'] as const;

export const COMMON_FEATURE_FLAGS = ['peanuts_online'] as const;

/** Maps a verification trust tier into calm display text and semantic tone. */
export function trustBadge(tier: string): BadgeInfo {
  switch (tier) {
    case 'official':
      return { label: 'Official', tone: 'ok' };
    case 'trusted_creator':
      return { label: 'Trusted Creator', tone: 'ok' };
    case 'local_unsigned':
      return { label: 'Local or Unsigned', tone: 'warn' };
    case 'revoked':
      return { label: 'Revoked', tone: 'bad' };
    case 'invalid':
      return { label: 'Invalid', tone: 'bad' };
    default:
      return { label: tier || 'Unknown', tone: 'warn' };
  }
}

/** Maps a signature check status string into a short badge. */
export function signatureBadge(status: string): BadgeInfo {
  switch (status) {
    case 'verified':
      return { label: 'Verified signature', tone: 'ok' };
    case 'unsigned':
      return { label: 'Unsigned', tone: 'warn' };
    case 'unknown-key':
      return { label: 'Signed by unknown key', tone: 'warn' };
    case 'revoked':
      return { label: 'Revoked key', tone: 'bad' };
    case 'invalid':
      return { label: 'Invalid signature', tone: 'bad' };
    default:
      return { label: status || 'Unknown', tone: 'mute' };
  }
}

/** Maps a granular .pnk update impact class into label, tone, and explanation. */
export function impactLabel(impact: string): ImpactInfo {
  switch (impact) {
    case 'none':
      return { label: 'No change', tone: 'mute', summary: 'Modules and metadata match' };
    case 'meta':
      return { label: 'Metadata', tone: 'ok', summary: 'Manifest or compatibility notes changed' };
    case 'play':
      return { label: 'Play', tone: 'ok', summary: 'Presets, display layout, or interface rules changed' };
    case 'content':
      return { label: 'Content', tone: 'warn', summary: 'Content recipes or mod overlays changed' };
    case 'shaders':
      return { label: 'Shaders', tone: 'warn', summary: 'Shader maps or shader modules changed' };
    case 'code':
      return { label: 'Code', tone: 'bad', summary: 'Typed patches, anchors, or profile code changed' };
    default:
      return { label: impact || 'Unknown', tone: 'mute', summary: 'Unclassified change' };
  }
}

/** Formats a target adapter from `studio_targets` for dropdown selection. */
export function targetDisplayLabel(target: TargetInfo): string {
  const ext = target.extension.startsWith('.') ? target.extension : `.${target.extension}`;
  return `${target.name} (${ext})`;
}

/** Filters targets that support project export without hardcoding any target id. */
export function exportableTargets(targets: TargetInfo[]): TargetInfo[] {
  return targets.filter((t) => t.canExport);
}

/** Formats an artifact format label such as `pnk`, `mnmf`, `mncf`. */
export function formatArtifactKind(kind: string): string {
  const clean = kind.trim().toLowerCase();
  if (!clean) return 'Artifact';
  return `.${clean}`;
}

/** Summarizes key conflicts from a content merge preview or apply report. */
export function conflictSummary(report: ContentMergeReport): {
  hasConflicts: boolean;
  count: number;
  tone: BadgeTone;
  text: string;
} {
  const count = report.conflicts.length;
  if (count === 0) {
    if (report.appliedRecipes.length === 0) {
      return { hasConflicts: false, count: 0, tone: 'mute', text: 'No recipes applied' };
    }
    return {
      hasConflicts: false,
      count: 0,
      tone: 'ok',
      text: `Conflict-free (${report.diffs.length} ${report.diffs.length === 1 ? 'change' : 'changes'})`,
    };
  }
  return {
    hasConflicts: true,
    count,
    tone: 'warn',
    text: `${count} key ${count === 1 ? 'conflict' : 'conflicts'} detected`,
  };
}

/** Splits comma- or whitespace-separated feature names into a clean unique list. */
export function parseFeaturesInput(raw: string, toggles: readonly string[] = []): string[] {
  const seen = new Set<string>();
  const out: string[] = [];
  for (const item of toggles) {
    const clean = item.trim();
    if (clean && !seen.has(clean)) {
      seen.add(clean);
      out.push(clean);
    }
  }
  for (const part of raw.split(/[\s,;]+/)) {
    const clean = part.trim();
    if (clean && !seen.has(clean)) {
      seen.add(clean);
      out.push(clean);
    }
  }
  return out;
}

/** Parses `left,top,right,bottom` text or returns null when empty. */
export function normalizeInsetsInput(raw: string): string | null {
  const trimmed = raw.trim();
  return trimmed.length > 0 ? trimmed : null;
}

export function formatBytes(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes < 0) return '0 B';
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KiB`;
  return `${(bytes / (1024 * 1024)).toFixed(2)} MiB`;
}

function asRecord(value: unknown): Record<string, unknown> | null {
  return value && typeof value === 'object' && !Array.isArray(value)
    ? (value as Record<string, unknown>)
    : null;
}

function asArray(value: unknown): unknown[] {
  return Array.isArray(value) ? value : [];
}

function asStr(value: unknown): string | null {
  return typeof value === 'string' ? value : null;
}

function asNum(value: unknown): number {
  return typeof value === 'number' && Number.isFinite(value) ? value : 0;
}

function asBool(value: unknown): boolean {
  return value === true;
}

/** Extracts structured target details from `UniversalVerifyReport.details` safely. */
export function extractVerifyDetails(report: UniversalVerifyReport): {
  modules: VerifyModuleRow[];
  files: VerifyFileRow[];
  compat: VerifyCompatSummary | null;
  signature: VerifySignatureSummary | null;
  buildResolution: VerifyBuildResolution | null;
  dumpMatch: VerifyDumpMatch | null;
  kinds: string[];
  gameEngine: string | null;
  gamePlatform: string | null;
  gameProgramId: string | null;
} {
  const d = asRecord(report.details) ?? {};

  const modules: VerifyModuleRow[] = asArray(d.modules)
    .map(asRecord)
    .filter((m): m is Record<string, unknown> => !!m)
    .map((m) => ({
      name: asStr(m.name) ?? '',
      declaredSha256: asStr(m.declaredSha256),
      computedSha256: asStr(m.computedSha256),
      impact: asStr(m.impact),
      fileCount: asNum(m.fileCount),
      status: asStr(m.status) ?? 'unknown',
    }));

  const files: VerifyFileRow[] = asArray(d.files)
    .map(asRecord)
    .filter((f): f is Record<string, unknown> => !!f)
    .map((f) => ({
      path: asStr(f.path) ?? '',
      sha256: asStr(f.sha256) ?? '',
      expect: asStr(f.expect) ?? '',
      status: asStr(f.status) ?? 'unknown',
    }));

  const compatRec = asRecord(d.compat);
  const compat: VerifyCompatSummary | null = compatRec
    ? {
        present: asBool(compatRec.present),
        format: asStr(compatRec.format),
        status: asStr(compatRec.status),
        confidence: asStr(compatRec.confidence),
        testedVersions: asArray(compatRec.testedVersions).filter((v): v is string => typeof v === 'string'),
        recommendedVersion: asStr(compatRec.recommendedVersion),
        summary: asStr(compatRec.summary),
        features: Object.fromEntries(
          Object.entries(asRecord(compatRec.features) ?? {}).filter(
            (entry): entry is [string, string] => typeof entry[1] === 'string',
          ),
        ),
        deviceReportCount: asNum(compatRec.deviceReportCount),
        knownIssueCount: asNum(compatRec.knownIssueCount),
      }
    : null;

  const sigRec = asRecord(d.signature);
  const signature: VerifySignatureSummary | null = sigRec
    ? {
        present: 'present' in sigRec ? asBool(sigRec.present) : true,
        status: asStr(sigRec.status) ?? asStr(sigRec.result) ?? 'unsigned',
        signers: asArray(sigRec.signers).filter((v): v is string => typeof v === 'string'),
        keyIds: asArray(sigRec.keyIds).filter((v): v is string => typeof v === 'string'),
      }
    : null;

  const brRec = asRecord(d.buildResolution);
  const buildResolution: VerifyBuildResolution | null = brRec
    ? {
        version: asStr(brRec.version),
        buildId: asStr(brRec.buildId) ?? '',
        status: asStr(brRec.status) ?? '',
        matchKind: asStr(brRec.matchKind) ?? '',
        shaderMode: asStr(brRec.shaderMode) ?? '',
        shaderFiles: asArray(brRec.shaderFiles).filter((v): v is string => typeof v === 'string'),
        seedsIndex: asStr(brRec.seedsIndex),
      }
    : null;

  const dmRec = asRecord(d.dumpMatch);
  const dumpMatch: VerifyDumpMatch | null = dmRec
    ? {
        dumpPath: asStr(dmRec.dumpPath) ?? '',
        dumpTitleId: asStr(dmRec.dumpTitleId),
        titleIdMatches: typeof dmRec.titleIdMatches === 'boolean' ? dmRec.titleIdMatches : null,
        dumpMainBuildId: asStr(dmRec.dumpMainBuildId),
        matchedBuildVersion: asStr(dmRec.matchedBuildVersion),
        romfsMarkerFound: typeof dmRec.romfsMarkerFound === 'boolean' ? dmRec.romfsMarkerFound : null,
      }
    : null;

  const kinds = asArray(d.kinds).filter((v): v is string => typeof v === 'string');
  const gameRec = asRecord(d.game);

  return {
    modules,
    files,
    compat,
    signature,
    buildResolution,
    dumpMatch,
    kinds,
    gameEngine: asStr(gameRec?.engine),
    gamePlatform: asStr(gameRec?.platform) ?? asStr(d.platform),
    gameProgramId: asStr(gameRec?.programId),
  };
}

/** Extracts generated module digests from an export report (`details.modules`). */
export function extractExportModules(report: UniversalExportReport): ExportModuleDigestRow[] {
  const details = asRecord(report.details);
  const mods = asRecord(details?.modules);
  if (!mods) return [];
  return Object.entries(mods)
    .map(([name, val]) => {
      const rec = asRecord(val);
      return {
        name,
        sha256: asStr(rec?.sha256) ?? '',
        impact: asStr(rec?.impact) ?? '',
        fileCount: asNum(rec?.fileCount),
      };
    })
    .sort((a, b) => a.name.localeCompare(b.name));
}
