import type {
  ContentListReport,
  ContentMergeReport,
  LabTarget,
  RecipeDraft,
  RecipeKind,
  RecipeLayer,
  TargetInfo,
  TargetValidation,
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

export const SMOKE_ASPECT_PRESETS = ['16:9', '20:9', '21:9', '4:3', '1:1'] as const;

export const VERSION_PRESETS = ['1.0.0', '1.0.1', '1.0.2', '1.1.0'] as const;

export const SMOKE_DURATION_PRESETS = [10, 20, 45, 90] as const;

export const COMMON_FEATURE_FLAGS = ['peanuts_online'] as const;

export const RECIPE_LAYERS: { value: RecipeLayer; label: string }[] = [
  { value: 'kit_content', label: 'kit_content (Kit layer)' },
  { value: 'mod', label: 'mod (Mod override layer)' },
  { value: 'display', label: 'display (Screen Fill layer)' },
];

export interface ContentEntryRow {
  key: string;
  original: string;
  current: string;
  dirty: boolean;
}

export interface RecipeDraftMeta {
  id: string;
  layer: RecipeLayer;
  when: string;
  locale: string;
  pinExpect: boolean;
  target?: string;
}

export interface RecipeDraftPreview {
  draft: RecipeDraft | null;
  error: string | null;
  toml: string;
  changedCount: number;
}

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
      return { label: 'Play', tone: 'ok', summary: 'Seeds, presets, or controller/UX layouts changed' };
    case 'content':
      return { label: 'Content', tone: 'warn', summary: 'Content recipes or UI display rules changed' };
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

/** Filters exportable targets that belong to the game-profile Kit domain (excluding `.mnmf` / `.mncf`). */
export function kitTargets(targets: TargetInfo[]): TargetInfo[] {
  return targets.filter((t) => t.canExport && (t.domain ? t.domain === 'kit' : t.id === 'peanuts'));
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

/** Returns only entries whose edited value differs from the original value, sorted by key. */
export function diffEditedEntries(
  original: Record<string, string>,
  edited: Record<string, string>,
): Record<string, string> {
  const out: Record<string, string> = {};
  for (const key of Object.keys(edited).sort()) {
    const nextVal = edited[key];
    if (nextVal !== undefined && nextVal !== original[key]) {
      out[key] = nextVal;
    }
  }
  return out;
}

/** Filters inspected content entries by key or value substring, merging active inline edits. */
export function filterEntries(
  entries: Record<string, string>,
  edits: Record<string, string>,
  query: string,
): ContentEntryRow[] {
  const q = query.trim().toLowerCase();
  const rows: ContentEntryRow[] = [];
  for (const [key, original] of Object.entries(entries)) {
    const hasEdit = Object.prototype.hasOwnProperty.call(edits, key);
    const current = hasEdit ? edits[key] : original;
    const dirty = current !== original;
    if (
      q.length === 0 ||
      key.toLowerCase().includes(q) ||
      original.toLowerCase().includes(q) ||
      current.toLowerCase().includes(q)
    ) {
      rows.push({ key, original, current, dirty });
    }
  }
  return rows;
}

/** Maps a `content.list` format string into an editable recipe kind, or null for archives/binaries. */
export function inferRecipeKind(format: string): RecipeKind | null {
  switch (format.trim().toLowerCase()) {
    case 'msbt':
      return 'msbt';
    case 'byml':
    case 'bgyml':
      return 'byml';
    case 'json':
      return 'json';
    case 'ini':
    case 'ue_ini':
      return 'ini';
    default:
      return null;
  }
}

/** Derives a portable recipe target string without leaking local machine directory prefixes. */
export function suggestedTargetString(path: string, inner: string | null): string {
  const normalized = path.trim().replace(/\\/g, '/');
  if (!normalized) return '';

  const lower = normalized.toLowerCase();
  const romfsMarker = '/romfs/';
  const markerIdx = lower.lastIndexOf(romfsMarker);
  let base: string;
  if (markerIdx >= 0) {
    base = `romfs:${normalized.slice(markerIdx + romfsMarker.length)}`;
  } else if (lower.startsWith('romfs/')) {
    base = `romfs:${normalized.slice('romfs/'.length)}`;
  } else {
    const parts = normalized.split('/').filter(Boolean);
    base = parts[parts.length - 1] ?? normalized;
  }

  const cleanInner = inner
    ? inner
        .trim()
        .replace(/\\/g, '/')
        .replace(/^\.\//, '')
        .replace(/^\/+/, '')
    : '';
  return cleanInner ? `${base}!${cleanInner}` : base;
}

function tomlQuoteString(value: string): string {
  let out = '"';
  for (const ch of value) {
    if (ch === '"' || ch === '\\') {
      out += `\\${ch}`;
    } else if (ch === '\n') {
      out += '\\n';
    } else if (ch === '\t') {
      out += '\\t';
    } else {
      const code = ch.codePointAt(0) ?? 0;
      if (code < 0x20 || code === 0x7f) {
        out += `\\u${code.toString(16).toUpperCase().padStart(4, '0')}`;
      } else {
        out += ch;
      }
    }
  }
  out += '"';
  return out;
}

function tomlQuoteKey(key: string): string {
  return /^[A-Za-z0-9_-]+$/.test(key) ? key : tomlQuoteString(key);
}

function tomlRenderScalarOrString(raw: string): string {
  const trimmed = raw.trim();
  if (trimmed === 'true' || trimmed === 'false') {
    return trimmed;
  }
  if (/^-?(?:0|[1-9][0-9]*)$/.test(trimmed)) {
    const n = Number(trimmed);
    if (Number.isSafeInteger(n)) {
      return trimmed;
    }
  }
  if (/^-?(?:0|[1-9][0-9]*)\.[0-9]+$/.test(trimmed)) {
    const n = Number(trimmed);
    if (Number.isFinite(n)) {
      return trimmed;
    }
  }
  return tomlQuoteString(raw);
}

function renderPreviewEntryValue(kind: RecipeKind, locale: string, value: string): string {
  if (kind === 'msbt') {
    return locale ? `{ ${tomlQuoteKey(locale)} = ${tomlQuoteString(value)} }` : tomlQuoteString(value);
  }
  if (kind === 'ini') {
    return tomlQuoteString(value);
  }
  return tomlRenderScalarOrString(value);
}

/** Builds a validated RecipeDraft and live TOML preview from inspected metadata and inline edits. */
export function buildRecipeDraftPreview(
  meta: RecipeDraftMeta,
  listReport: ContentListReport | null,
  edits: Record<string, string>,
): RecipeDraftPreview {
  if (!listReport) {
    return { draft: null, error: 'Inspect a content file first.', toml: '', changedCount: 0 };
  }
  const kind = inferRecipeKind(listReport.format);
  if (!kind) {
    return {
      draft: null,
      error: 'Open an MSBT, BYML, JSON, or INI file or archive member to edit entries.',
      toml: '',
      changedCount: 0,
    };
  }

  const entries = diffEditedEntries(listReport.entries, edits);
  const changedCount = Object.keys(entries).length;
  const id = meta.id.trim();
  const target = (meta.target?.trim() || suggestedTargetString(listReport.path, listReport.innerPath)).trim();
  const when = meta.when.trim() || null;
  const locale = meta.locale.trim();
  const expectSha256 = meta.pinExpect ? listReport.sha256 : null;
  const expectFormat = kind === 'ini' ? 'ue_ini' : kind;

  const lines: string[] = [
    'format = "mistel-content-patch/1"',
    `layer = ${tomlQuoteString(meta.layer)}`,
    '',
    '[[patch]]',
    `id = ${tomlQuoteString(id || 'custom-content-patch')}`,
  ];
  if (when) {
    lines.push(`when = ${tomlQuoteString(when)}`);
  }
  lines.push(`kind = ${tomlQuoteString(expectFormat)}`);
  lines.push(`target = ${tomlQuoteString(target)}`);
  lines.push(`expect_format = ${tomlQuoteString(expectFormat)}`);
  if (expectSha256) {
    lines.push(`expect_sha256 = ${tomlQuoteString(expectSha256)}`);
  }
  lines.push('', '[patch.entries]');
  for (const [k, v] of Object.entries(entries)) {
    lines.push(`${tomlQuoteKey(k)} = ${renderPreviewEntryValue(kind, locale, v)}`);
  }
  const toml = `${lines.join('\n')}\n`;

  let error: string | null = null;
  if (!id) {
    error = 'Enter a recipe patch id.';
  } else if (!target) {
    error = 'Target path is required.';
  } else if (changedCount === 0) {
    error = 'Edit at least one entry above to build a recipe.';
  }

  const draft: RecipeDraft | null =
    error === null
      ? {
          id,
          layer: meta.layer,
          when,
          kind,
          target,
          expectSha256,
          expectFormat,
          locale,
          entries,
        }
      : null;

  return { draft, error, toml, changedCount };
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

/** Joins path segments while preserving `/` or `\\` separator conventions of `base`. */
export function joinPath(base: string, ...parts: string[]): string {
  const cleanBase = base.trim().replace(/[\\/]+$/, '');
  const sep = cleanBase.includes('\\') && !cleanBase.includes('/') ? '\\' : '/';
  const cleanedParts = parts.map((p) => p.replace(/^[\\/]+|[\\/]+$/g, '')).filter(Boolean);
  if (!cleanBase) return cleanedParts.join(sep);
  return [cleanBase, ...cleanedParts].join(sep);
}

/** Clamps smoke run duration into Mistel's safe 5..120s window (defaults to 20s). */
export function parseSmokeSeconds(raw: string | number): number {
  const n = typeof raw === 'number' ? raw : Number.parseInt(String(raw).trim(), 10);
  if (!Number.isFinite(n) || n <= 0) return 20;
  return Math.max(5, Math.min(120, Math.round(n)));
}

/** Formats a discovered lab target for concise selection lists. */
export function labTargetLabel(target: LabTarget): string {
  const kindTag = target.kind === 'android-adb' ? 'ADB' : 'Desktop';
  return `${target.label} (${kindTag}, ${target.arch})`;
}

/** Semantic status tone for a discovered lab target. */
export function labTargetTone(target: LabTarget): BadgeTone {
  return target.usable ? 'ok' : 'bad';
}

/** Accurate headline distinguishing a synthetic package allowlist check from a device-verified target. */
export function validationHeadline(v: TargetValidation): string {
  const note = v.note.toLowerCase();
  if (note.includes('device') || note.includes('serial') || note.includes('sandbox')) {
    return 'Target verified on test device';
  }
  return 'Target allowlisted (device check runs on push/smoke)';
}
