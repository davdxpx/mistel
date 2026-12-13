import type {
  AbiHoldInfo,
  CertificateInfo,
  ContentListReport,
  ContentMergeReport,
  DeviceReportDraft,
  LabTarget,
  Problem,
  RecipeDraft,
  SafeInsets,
  SmokeAspectRun,
  SmokeReport,
  RecipeKind,
  RecipeLayer,
  TargetInfo,
  TargetValidation,
  UniversalExportReport,
  UniversalVerifyReport,
  VerifyAbiSummary,
  VerifyBuildResolution,
  VerifyCompatSummary,
  VerifyDumpMatch,
  VerifyFileRow,
  VerifyModuleRow,
  VerifyRuntimeSummary,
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
  /** Digest of the rewriter part (display: [resolution] and [camera]), when the module has one. */
  codeSha256?: string | null;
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

/** Maps a delegation certificate role into a calm badge label and semantic tone. */
export function delegationRoleBadge(role: string | null): BadgeInfo {
  switch (role) {
    case 'official_catalog':
      return { label: 'Official Catalog', tone: 'ok' };
    case 'trusted_ci':
      return { label: 'Trusted CI', tone: 'ok' };
    case 'maintainer':
      return { label: 'Maintainer', tone: 'ok' };
    default: {
      const clean = role?.trim() ?? '';
      return clean ? { label: clean, tone: 'warn' } : { label: 'Unknown role', tone: 'mute' };
    }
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
      return {
        label: 'Code',
        tone: 'bad',
        summary: 'Typed patches, anchors, profile code, or the screen resolution and camera changed',
      };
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

function asOptNum(value: unknown): number | null {
  return typeof value === 'number' && Number.isFinite(value) ? value : null;
}

function asBool(value: unknown): boolean {
  return value === true;
}

function extractCertificateInfo(raw: unknown): CertificateInfo | null {
  const c = asRecord(raw);
  if (!c) return null;
  return {
    present: 'present' in c ? asBool(c.present) : true,
    format: asStr(c.format),
    delegatedKeyId: asStr(c.delegatedKeyId),
    delegatedPubkeyHex: asStr(c.delegatedPubkeyHex),
    role: asStr(c.role),
    scopeTitleIds: asArray(c.scopeTitleIds).filter((v): v is string => typeof v === 'string'),
    validFrom: asStr(c.validFrom),
    expiresAt: asStr(c.expiresAt),
    signedByRootKeyId: asStr(c.signedByRootKeyId),
    rootTrusted: typeof c.rootTrusted === 'boolean' ? c.rootTrusted : null,
    revoked: asBool(c.revoked),
    dateValid: typeof c.dateValid === 'boolean' ? c.dateValid : null,
    validAtDate: asStr(c.validAtDate),
    errors: asArray(c.errors).filter((v): v is string => typeof v === 'string'),
  };
}

/** Extracts structured target details from `UniversalVerifyReport.details` safely. */
export function extractVerifyDetails(report: UniversalVerifyReport): {
  modules: VerifyModuleRow[];
  files: VerifyFileRow[];
  abi: VerifyAbiSummary | null;
  runtime: VerifyRuntimeSummary | null;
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
        tempCAvg: asOptNum(compatRec.tempCAvg),
        tempCPeak: asOptNum(compatRec.tempCPeak),
        powerWAvg: asOptNum(compatRec.powerWAvg),
        cpuFrameMs: asOptNum(compatRec.cpuFrameMs),
        gpuFrameMs: asOptNum(compatRec.gpuFrameMs),
        ramPeakMb: asOptNum(compatRec.ramPeakMb),
        ramDriftMbPerMin: asOptNum(compatRec.ramDriftMbPerMin),
        renderPassesAvg: asOptNum(compatRec.renderPassesAvg),
      }
    : null;

  const abiRec = asRecord(d.abi);
  const engineHolds: AbiHoldInfo[] = asArray(abiRec?.engineHolds)
    .map(asRecord)
    .filter((h): h is Record<string, unknown> => !!h)
    .map((h) => ({ gate: asStr(h.gate) ?? '', reason: asStr(h.reason) ?? '' }))
    .filter((h) => h.gate !== '');
  const abi: VerifyAbiSummary | null = abiRec && asBool(abiRec.present)
    ? {
        coreApi: asOptNum(abiRec.coreApi),
        minApp: asStr(abiRec.minApp),
        profileSchema: asOptNum(abiRec.profileSchema),
        shaderChain: asOptNum(abiRec.shaderChain),
        engineBaseline: asOptNum(abiRec.engineBaseline),
        engineHolds,
      }
    : null;

  const patchesRec = asRecord(d.patches);
  const runtime: VerifyRuntimeSummary | null =
    patchesRec && asBool(patchesRec.hasRuntimeConfig)
      ? {
          hasRuntimeConfig: true,
          engineFamily: asStr(patchesRec.runtimeEngineFamily),
          preset: asStr(patchesRec.runtimePreset),
          driverOverrideBackends: asArray(patchesRec.driverOverrideBackends).filter(
            (v): v is string => typeof v === 'string',
          ),
          legacyEnvCount: asNum(patchesRec.legacyEnvCount),
        }
      : null;

  const sigRec = asRecord(d.signature);
  const signature: VerifySignatureSummary | null = sigRec
    ? {
        present: 'present' in sigRec ? asBool(sigRec.present) : true,
        status: asStr(sigRec.status) ?? asStr(sigRec.result) ?? 'unsigned',
        signers: asArray(sigRec.signers).filter((v): v is string => typeof v === 'string'),
        keyIds: asArray(sigRec.keyIds).filter((v): v is string => typeof v === 'string'),
        delegatedByRoot: asStr(sigRec.delegatedByRoot),
        delegationRole: asStr(sigRec.delegationRole),
        certificate: extractCertificateInfo(sigRec.certificate),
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
    abi,
    runtime,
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

/** Formats a verification report into a GitHub-ready Markdown summary, omitting local filesystem paths. */
export function formatVerifyMarkdown(report: UniversalVerifyReport): string {
  const det = extractVerifyDetails(report);
  const tb = trustBadge(report.trustTier);
  const esc = (v: string) => v.replace(/\|/g, '\\|').replace(/\r?\n/g, ' ').trim();
  const title = esc(report.identity.name || report.identity.id || 'Artifact');
  const version = report.identity.version ? ` v${esc(report.identity.version)}` : '';
  const statusWord = report.ok ? 'Passed' : 'Failed';

  const lines: string[] = [
    `### Verification: ${title}${version} (\`.${esc(report.artifactKind)}\`) — ${statusWord}`,
    '',
    '| Field | Value |',
    '| --- | --- |',
    `| Identity | \`${esc(report.identity.id ?? 'unknown')}\` · Title ID \`${esc(report.identity.titleId ?? 'none')}\` · Target \`${esc(report.targetId)}\` |`,
    `| Trust Tier | ${esc(tb.label)} (\`${esc(report.trustTier)}\`) |`,
  ];

  if (det.signature) {
    const sb = signatureBadge(det.signature.status);
    const sigParts: string[] = [sb.label];
    if (det.signature.signers.length > 0 || det.signature.keyIds.length > 0) {
      const signerText = det.signature.signers.join(', ') || 'unnamed';
      const keyText = det.signature.keyIds.join(', ');
      sigParts.push(keyText ? `${signerText} (\`${keyText}\`)` : signerText);
    }
    const cert = det.signature.certificate;
    const role = det.signature.delegationRole ?? cert?.role ?? null;
    const rootId = cert?.signedByRootKeyId ?? det.signature.delegatedByRoot ?? null;
    if (cert?.present || rootId) {
      const certParts: string[] = [];
      if (role) certParts.push(`role: ${delegationRoleBadge(role).label}`);
      if (rootId) certParts.push(`root: \`${rootId}\``);
      if (cert?.delegatedKeyId) certParts.push(`key: \`${cert.delegatedKeyId}\``);
      if (cert?.validFrom || cert?.expiresAt) {
        certParts.push(`window: ${cert.validFrom ?? '..'} .. ${cert.expiresAt ?? '..'}`);
      }
      if (cert && cert.scopeTitleIds.length > 0) {
        certParts.push(`scope: ${cert.scopeTitleIds.map((t) => `\`${t}\``).join(', ')}`);
      }
      if (cert?.revoked) certParts.push('REVOKED');
      if (cert?.dateValid === false) certParts.push('expired/not yet valid');
      sigParts.push(`cert (${certParts.join(', ')})`);
    }
    lines.push(`| Signature / Cert | ${esc(sigParts.join(' · '))} |`);
  }

  if (det.abi || det.runtime) {
    const abiParts: string[] = [];
    if (det.abi) {
      abiParts.push(`baseline ${det.abi.engineBaseline ?? 'unset'}`);
      if (det.abi.coreApi !== null) abiParts.push(`core_api ${det.abi.coreApi}`);
      if (det.abi.profileSchema !== null) abiParts.push(`schema ${det.abi.profileSchema}`);
      if (det.abi.shaderChain !== null) abiParts.push(`shader_chain ${det.abi.shaderChain}`);
      if (det.abi.engineHolds.length > 0) {
        abiParts.push(`holds: ${det.abi.engineHolds.map((h) => h.gate).join(', ')}`);
      }
    }
    if (det.runtime) {
      abiParts.push(
        `runtime ${det.runtime.engineFamily ?? 'unset'}${det.runtime.preset ? ` (${det.runtime.preset})` : ''}`,
      );
      if (det.runtime.driverOverrideBackends.length > 0) {
        abiParts.push(`overrides: ${det.runtime.driverOverrideBackends.join(', ')}`);
      }
      if (det.runtime.legacyEnvCount > 0) {
        abiParts.push(`legacy env: ${det.runtime.legacyEnvCount}`);
      }
    }
    lines.push(`| ABI / Runtime | ${esc(abiParts.join(' · '))} |`);
  }

  if (det.buildResolution || det.dumpMatch) {
    const buildParts: string[] = [];
    if (det.buildResolution) {
      buildParts.push(
        `build ${det.buildResolution.version ?? '?'} (${det.buildResolution.status}, ${det.buildResolution.matchKind})`,
      );
      if (det.buildResolution.shaderMode) {
        buildParts.push(`shaders: ${det.buildResolution.shaderMode}`);
      }
    }
    if (det.dumpMatch) {
      if (det.dumpMatch.titleIdMatches === false) {
        buildParts.push(`dump mismatch (\`${det.dumpMatch.dumpTitleId ?? 'unknown'}\`)`);
      } else if (det.dumpMatch.matchedBuildVersion) {
        buildParts.push(`dump matched ${det.dumpMatch.matchedBuildVersion}`);
      } else if (det.dumpMatch.dumpMainBuildId) {
        buildParts.push(`dump Build ID \`${det.dumpMatch.dumpMainBuildId}\``);
      }
    }
    if (buildParts.length > 0) {
      lines.push(`| Build Resolution | ${esc(buildParts.join(' · '))} |`);
    }
  }

  if (det.compat?.present) {
    const compatParts: string[] = [
      `${det.compat.status ?? 'unknown'} (${det.compat.confidence ?? 'unrated'})`,
      `reports: ${det.compat.deviceReportCount}`,
      `issues: ${det.compat.knownIssueCount}`,
    ];
    if (det.compat.testedVersions.length > 0) {
      compatParts.push(`tested: ${det.compat.testedVersions.join(', ')}`);
    }
    if (det.compat.tempCAvg !== null && det.compat.tempCAvg !== undefined) {
      compatParts.push(`temp ${det.compat.tempCAvg}C${det.compat.tempCPeak != null ? ` / ${det.compat.tempCPeak}C peak` : ''}`);
    }
    if (det.compat.powerWAvg !== null && det.compat.powerWAvg !== undefined) {
      compatParts.push(`power ${det.compat.powerWAvg}W`);
    }
    if (det.compat.cpuFrameMs != null || det.compat.gpuFrameMs != null) {
      compatParts.push(`frame CPU ${det.compat.cpuFrameMs ?? '--'}ms / GPU ${det.compat.gpuFrameMs ?? '--'}ms`);
    }
    if (det.compat.ramPeakMb !== null && det.compat.ramPeakMb !== undefined) {
      compatParts.push(`RAM ${det.compat.ramPeakMb}MB${det.compat.ramDriftMbPerMin != null ? ` (drift ${det.compat.ramDriftMbPerMin}MB/min)` : ''}`);
    }
    lines.push(`| Compat / Thermals | ${esc(compatParts.join(' · '))} |`);
  }

  if (det.modules.length > 0) {
    lines.push('', '| Module | Impact | Files | Status | SHA-256 |', '| --- | --- | ---: | --- | --- |');
    for (const mod of det.modules) {
      const imp = impactLabel(mod.impact ?? '').label;
      const hash = mod.computedSha256 ?? mod.declaredSha256 ?? 'none';
      const short = hash === 'none' ? 'none' : `\`${hash.slice(0, 16)}\``;
      lines.push(`| \`${esc(mod.name)}\` | ${esc(imp)} | ${mod.fileCount} | ${esc(mod.status)} | ${short} |`);
    }
  }

  return lines.join('\n');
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
        codeSha256: asStr(rec?.codeSha256),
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
  if (v.checkedOnDevice !== undefined) {
    return v.checkedOnDevice ? 'Target verified on test device' : 'Target allowlisted (device check runs on push/smoke)';
  }
  // Older backends without checkedOnDevice: read the note.
  const note = v.note.toLowerCase();
  if (note.includes('device') || note.includes('serial') || note.includes('sandbox')) {
    return 'Target verified on test device';
  }
  return 'Target allowlisted (device check runs on push/smoke)';
}

/** The recipe layers Kit Studio writes for a build kit. */
export const KIT_RECIPE_LAYERS: { value: RecipeLayer; label: string }[] = [
  { value: 'kit_content', label: 'kit_content' },
  { value: 'display', label: 'display' },
];

/** Trust tiers a kit can be installed at (doc 02). */
export type KitTier = 'official' | 'trusted' | 'local';
/** Canonical capability gates, as pnk-rust trust.rs and pnk-java TrustEvaluator name them. */
export type Gate = 'auto_allowed' | 'notice_required' | 'opt_in_off_by_default' | 'not_requested';

export const GATE_ORDER: Gate[] = ['auto_allowed', 'notice_required', 'opt_in_off_by_default', 'not_requested'];

/** What players read for each gate. */
export const GATE_WORDS: Record<Gate, { title: string; tone: BadgeTone }> = {
  auto_allowed: { title: 'Turns on with the kit', tone: 'ok' },
  notice_required: { title: 'Shown before install', tone: 'warn' },
  opt_in_off_by_default: { title: 'Off unless allowed', tone: 'bad' },
  not_requested: { title: 'Not used by this kit', tone: 'mute' },
};

/** Capabilities in sheet order, with the words players read. */
export const CAPABILITY_WORDS: Record<string, string> = {
  content_recipes: 'Menu text and other content recipes',
  native_screen_fill: 'Fills the whole screen, HUD to the edges',
  runtime_tuning: 'Memory and performance settings',
  typed_patches: 'Small, checked code fixes',
  anchors: 'Hook points mods can attach to',
  raw_code_cuts: 'Custom code the app cannot check by type',
  custom_readers: 'Archive readers for this game',
};

// Tier 2 and tier 3 gates per capability, mirroring evaluate_capabilities in pnk-rust trust.rs.
const GATE_RULES: Record<string, [Gate, Gate]> = {
  runtime_tuning: ['auto_allowed', 'notice_required'],
  typed_patches: ['auto_allowed', 'notice_required'],
  raw_code_cuts: ['notice_required', 'opt_in_off_by_default'],
  content_recipes: ['auto_allowed', 'auto_allowed'],
  native_screen_fill: ['auto_allowed', 'auto_allowed'],
  custom_readers: ['notice_required', 'opt_in_off_by_default'],
  anchors: ['auto_allowed', 'notice_required'],
};

/** The gate a capability gets at a tier. Undeclared capabilities are not requested. */
export function gateFor(cap: string, tier: KitTier, declared = true): Gate {
  if (!declared) return 'not_requested';
  if (tier === 'official') return 'auto_allowed';
  const rule = GATE_RULES[cap];
  if (!rule) return 'auto_allowed';
  return tier === 'trusted' ? rule[0] : rule[1];
}

/** Maps a verify report's trust tier onto the three install tiers. */
export function kitTierOf(trustTier: string | null | undefined): KitTier {
  if (trustTier === 'official') return 'official';
  if (trustTier === 'trusted_creator') return 'trusted';
  return 'local';
}

/** Declared capabilities grouped by the gate players meet, in sheet order. */
export function groupByGate(capabilities: Record<string, boolean>, tier: KitTier): Record<Gate, string[]> {
  const out: Record<Gate, string[]> = { auto_allowed: [], notice_required: [], opt_in_off_by_default: [], not_requested: [] };
  for (const cap of Object.keys(CAPABILITY_WORDS)) {
    out[gateFor(cap, tier, capabilities[cap] === true)].push(cap);
  }
  return out;
}

/** One line of "Checks before export". `open` means not checked yet (run Check). */
export interface ExportCheck {
  id: string;
  label: string;
  state: 'ok' | 'fail' | 'open';
}

/**
 * The checks shown before export, from the last Check or export report and the last problem. A failed export names
 * its problem code; the check it belongs to turns red, the others stay as they were.
 */
export function exportChecks(input: {
  report: UniversalExportReport | null;
  problem: Problem | null;
  signing: boolean;
}): ExportCheck[] {
  const code = input.problem?.code ?? '';
  const ran = input.report !== null || code !== '';
  const passed = input.report !== null && input.report.verifyReport.ok;
  const state = (failCodes: string[], okWhen = passed): ExportCheck['state'] => {
    if (failCodes.some((c) => code === c || code.startsWith(c + '.'))) return 'fail';
    if (!ran) return 'open';
    return okWhen ? 'ok' : code ? 'open' : 'fail';
  };
  return [
    { id: 'zero', label: 'No game files, keys or compiled shaders', state: state(['forbidden', 'zero_data']) },
    { id: 'order', label: input.signing ? 'kit.toml first, kit.sig second, both stored' : 'kit.toml first, stored', state: state(['container', 'zip']) },
    { id: 'layers_known', label: 'Every recipe has a known layer', state: state(['recipe.unknown_layer']) },
    { id: 'digests', label: 'Module digests match their files', state: state(['digest', 'schema']) },
    { id: 'output', label: 'Output next to the project, not inside it', state: state(['export.output_inside']) },
    { id: 'signer', label: input.signing ? 'Signed with a key of yours' : 'Unsigned: for your own tests', state: input.signing ? state(['sign.no_key', 'sign.key_locked']) : 'open' },
  ];
}

/** Safe inset presets for the sliders (fractions of the screen per edge). */
export const INSET_PRESETS: { id: string; label: string; insets: SafeInsets }[] = [
  { id: 'none', label: 'None', insets: { left: 0, top: 0, right: 0, bottom: 0 } },
  { id: 'punch', label: 'Punch-hole left', insets: { left: 0.035, top: 0, right: 0, bottom: 0 } },
  { id: 'round', label: 'Rounded corners', insets: { left: 0.015, top: 0.02, right: 0.015, bottom: 0.02 } },
];

/** Reads `left,top,right,bottom` text into insets; empty or broken text is no insets. */
export function insetsFromText(text: string): SafeInsets {
  const parts = text.split(',').map((p) => Number.parseFloat(p.trim()));
  const at = (i: number) => (Number.isFinite(parts[i]) ? Math.min(0.25, Math.max(0, parts[i])) : 0);
  return { left: at(0), top: at(1), right: at(2), bottom: at(3) };
}

/** Writes insets as the `left,top,right,bottom` text the planner takes, or '' when all are zero. */
export function insetsToText(i: SafeInsets): string {
  const vals = [i.left, i.top, i.right, i.bottom];
  if (vals.every((v) => v === 0)) return '';
  return vals.map((v) => String(Math.round(v * 1000) / 1000)).join(',');
}

/** What changed for one shape between two smoke runs. */
export interface PassDelta {
  missingFewer: number;
  fpsP1Delta: number | null;
}

export function passDelta(prev: SmokeAspectRun | undefined, cur: SmokeAspectRun): PassDelta | null {
  if (!prev) return null;
  const p1 = prev.fpsP1 !== null && cur.fpsP1 !== null ? Math.round((cur.fpsP1 - prev.fpsP1) * 10) / 10 : null;
  return { missingFewer: prev.missingShaders.length - cur.missingShaders.length, fpsP1Delta: p1 };
}

/** The same shape in an earlier run, if it was played there. */
export function previousPass(runs: SmokeReport[], runIndex: number, aspect: string): SmokeAspectRun | undefined {
  for (let i = runIndex - 1; i >= 0; i--) {
    const hit = runs[i].runs.find((r) => r.aspect === aspect && !runs[i].dryRun);
    if (hit) return hit;
  }
  return undefined;
}

/** A device report draft from a live pass, for the creator to confirm. */
export function deviceReportDraft(input: {
  device: string;
  gameVersion: string;
  kitVersion: string | null;
  pass: SmokeAspectRun;
  today: string;
}): DeviceReportDraft {
  const ok = input.pass.errorLines.length === 0;
  return {
    device: input.device,
    gameVersion: input.gameVersion,
    kitVersion: input.kitVersion,
    status: ok ? 'playable' : 'ingame',
    fpsAvg: input.pass.fpsAvg,
    fpsP1: input.pass.fpsP1,
    tempCAvg: input.pass.tempCAvg ?? null,
    tempCPeak: input.pass.tempCPeak ?? null,
    powerWAvg: input.pass.powerWAvg ?? null,
    cpuFrameMs: input.pass.cpuFrameMs ?? null,
    gpuFrameMs: input.pass.gpuFrameMs ?? null,
    ramPeakMb: input.pass.ramPeakMb ?? null,
    ramDriftMbPerMin: input.pass.ramDriftMbPerMin ?? null,
    renderPassesAvg: input.pass.renderPassesAvg ?? null,
    screenShape: input.pass.aspect,
    testedOn: input.today,
    notes: input.pass.missingShaders.length ? `${input.pass.missingShaders.length} shaders built during play` : null,
  };
}
