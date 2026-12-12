export type StudioSubView = 'verify' | 'export' | 'content';

export interface TargetInfo {
  id: string;
  name: string;
  extension: string;
  description: string;
  canExport: boolean;
  canVerify: boolean;
}

export interface ArtifactIdentity {
  format: string | null;
  id: string | null;
  titleId: string | null;
  name: string | null;
  version: string | null;
  authors: string[];
  license: string | null;
  source: string | null;
  summary: string | null;
}

export interface UniversalVerifyReport {
  ok: boolean;
  artifactKind: string;
  targetId: string;
  identity: ArtifactIdentity;
  trustTier: string;
  capabilities: Record<string, boolean>;
  details: Record<string, unknown>;
  warnings: string[];
  errors: string[];
}

export interface UniversalExportReport {
  ok: boolean;
  targetId: string;
  extension: string;
  projectFormat: string;
  projectDir: string;
  outputPath: string;
  dryRun: boolean;
  written: boolean;
  signed: boolean;
  archiveBytes: number;
  entryCount: number;
  verifyReport: UniversalVerifyReport;
  details: Record<string, unknown>;
}

export interface KitDiffChange {
  module: string;
  kind: string;
  impact: string;
  oldSha256: string | null;
  newSha256: string | null;
}

export interface KitDiffReport {
  oldId: string;
  newId: string;
  oldTitleId: string;
  newTitleId: string;
  sameGame: boolean;
  oldVersion: string;
  newVersion: string;
  versionChanged: boolean;
  metadataChanged: boolean;
  impact: string;
  changes: KitDiffChange[];
  addedModules: string[];
  removedModules: string[];
  modifiedModules: string[];
}

export interface ArchiveMemberInfo {
  name: string;
  size: number;
  format: string;
}

export interface ContentListReport {
  path: string;
  innerPath: string | null;
  format: string;
  wasYaz0: boolean;
  endian: string | null;
  sha256: string;
  entryCount: number;
  entries: Record<string, string>;
  archiveMembers: ArchiveMemberInfo[];
}

export interface AppliedRecipe {
  id: string;
  source: string;
  layer: string;
  kind: string;
  target: string;
  entryCount: number;
}

export interface SkippedRecipe {
  id: string;
  source: string;
  layer: string;
  reason: string;
  detail: string;
}

export interface KeyDiff {
  target: string;
  key: string;
  recipeId: string;
  before: string | null;
  after: string;
}

export interface KeyConflict {
  target: string;
  key: string;
  winnerRecipeId: string;
  loserRecipeId: string;
  previousValue: string;
  newValue: string;
}

export interface ContentMergeReport {
  ok: boolean;
  format: string;
  wasYaz0: boolean;
  inputSha256: string;
  outputSha256: string;
  changed: boolean;
  appliedRecipes: AppliedRecipe[];
  skippedRecipes: SkippedRecipe[];
  diffs: KeyDiff[];
  conflicts: KeyConflict[];
  warnings: string[];
}

export interface ContentApplyReport {
  inputPath: string;
  outputPath: string;
  written: boolean;
  outputBytes: number;
  merge: ContentMergeReport;
}

export type RecipeLayer = 'display' | 'kit_content' | 'mod';
export type RecipeKind = 'msbt' | 'byml' | 'json' | 'ini';

export interface RecipeDraft {
  id: string;
  layer: RecipeLayer;
  when: string | null;
  kind: RecipeKind;
  target: string;
  expectSha256: string | null;
  expectFormat: string | null;
  locale: string;
  entries: Record<string, string>;
}

export interface RecipeSaveReport {
  ok: boolean;
  outputPath: string;
  patchId: string;
  entryCount: number;
  bytes: number;
  sha256: string;
  toml: string;
}

export interface DisplayPlanArgs {
  screenTomlPath: string;
  aspect: string;
  mode: OperationMode;
  insets: string | SafeInsets | null;
  panesJsonPath: string | null;
  blytPath?: string | null;
}

export type OperationMode = 'handheld' | 'docked';

export interface SafeInsets {
  left: number;
  top: number;
  right: number;
  bottom: number;
}

export interface Rect {
  x: number;
  y: number;
  w: number;
  h: number;
}

export interface ResolutionPlan {
  mode: string;
  strategy: string;
  baseWidth: number;
  baseHeight: number;
  align: number;
  width: number;
  height: number;
  requestedAspect: number;
  effectiveAspect: number;
  actualAspect: number;
  orientation: string;
  clamped: boolean;
  fallbackTo169: boolean;
  aspectScaleX: number;
  aspectScaleY: number;
  anchor: string | null;
}

export interface MovieRectPlan {
  mode: string;
  fitKind: string;
  pixels: Rect;
  normalized: Rect;
}

export interface CameraPlan {
  fovMode: string;
  unconstrainAspect: boolean;
  aspectScaleX: number;
  aspectScaleY: number;
  movie: MovieRectPlan;
}

export interface UiWarning {
  paneId: string;
  code: string;
  message: string;
}

export interface PlannedUiPane {
  id: string;
  role: string;
  anchor: string;
  original: Rect;
  placed: Rect;
  deltaX: number;
  deltaY: number;
  safeAreaClamped: boolean;
}

export interface UiLayoutPlan {
  uiMode: string;
  engineRules: string | null;
  designWidth: number;
  designHeight: number;
  liveWidth: number;
  liveHeight: number;
  effectiveInsets: SafeInsets;
  safeRect: Rect;
  panes: PlannedUiPane[];
  warnings: UiWarning[];
}

export interface DisplayPlanReport {
  ok: boolean;
  grade: string;
  respectSafeInsets: boolean;
  safeAreaMarginPct: number;
  targetSpec: string;
  inputInsets: SafeInsets;
  resolution: ResolutionPlan;
  camera: CameraPlan;
  ui: UiLayoutPlan | null;
  warnings: string[];
}

export interface VerifyModuleRow {
  name: string;
  declaredSha256: string | null;
  computedSha256: string | null;
  impact: string | null;
  fileCount: number;
  status: string;
}

export interface VerifyFileRow {
  path: string;
  sha256: string;
  expect: string;
  status: string;
}

export interface VerifyCompatSummary {
  present: boolean;
  format: string | null;
  status: string | null;
  confidence: string | null;
  testedVersions: string[];
  recommendedVersion: string | null;
  summary: string | null;
  features: Record<string, string>;
  deviceReportCount: number;
  knownIssueCount: number;
}

export interface VerifySignatureSummary {
  present: boolean;
  status: string;
  signers: string[];
  keyIds: string[];
}

export interface VerifyBuildResolution {
  version: string | null;
  buildId: string;
  status: string;
  matchKind: string;
  shaderMode: string;
  shaderFiles: string[];
  seedsIndex: string | null;
}

export interface VerifyDumpMatch {
  dumpPath: string;
  dumpTitleId: string | null;
  titleIdMatches: boolean | null;
  dumpMainBuildId: string | null;
  matchedBuildVersion: string | null;
  romfsMarkerFound?: boolean | null;
}

export interface StudioBackend {
  targets(): Promise<TargetInfo[]>;
  verify(path: string, dump: string | null, trust: string | null): Promise<UniversalVerifyReport>;
  exportProject(
    target: string,
    projectDir: string,
    outputPath: string,
    dryRun: boolean,
  ): Promise<UniversalExportReport>;
  diff(oldPath: string, newPath: string): Promise<KitDiffReport>;
  contentList(path: string, inner: string | null): Promise<ContentListReport>;
  contentPreview(
    target: string,
    recipes: string[],
    features: string[],
    locale: string | null,
  ): Promise<ContentMergeReport>;
  contentApply(
    input: string,
    output: string,
    recipes: string[],
    features: string[],
    locale: string | null,
  ): Promise<ContentApplyReport>;
  contentSaveRecipe(
    outputPath: string,
    draft: RecipeDraft,
    sourceFile: string | null,
  ): Promise<RecipeSaveReport>;
  displayPlan(
    screenTomlPath: string,
    aspect: string,
    mode: OperationMode,
    insets: string | SafeInsets | null,
    panesJsonPath: string | null,
    blytPath?: string | null,
  ): Promise<DisplayPlanReport>;
}
