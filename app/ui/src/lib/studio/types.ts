export type StudioSubView = 'recomp' | 'init' | 'profile' | 'content' | 'display' | 'lab' | 'export' | 'verify';

export interface RecompEnvConfig {
  activeEngine?: string | null;
  peanutsRepo: string | null;
  prodKeys: string | null;
  firmware: string | null;
  python: string | null;
  nximportCli: string | null;
  workRoot: string | null;
  toolchainDir?: string | null;
  engines?: Record<string, string>;
}

export interface ToolchainProgress {
  stage: string;
  step: number;
  totalSteps: number;
  message: string;
  doneBytes: number;
  totalBytes: number | null;
  logLine: string | null;
}

export interface ToolchainStatus {
  ready: boolean;
  micromambaInstalled: boolean;
  envInstalled: boolean;
  gitPath: string | null;
  pythonPath: string | null;
  cmakePath: string | null;
  gccPath: string | null;
  importerPath: string | null;
  engineConnected: boolean;
  keysConfigured: boolean;
  toolchainDir: string;
  workRoot: string;
}

export interface ToolchainInstallResult {
  ok: boolean;
  status: ToolchainStatus;
  warnings: string[];
}

export interface EngineDescriptor {
  id: string;
  name: string;
  format: string;
  status: string;
  summary: string;
  officialRepo: string | null;
  defaultBranch: string | null;
  connected: boolean;
  active: boolean;
  localPath: string | null;
  managedDefaultPath: string;
}

export interface ConnectEngineOptions {
  engineId: string;
  localPath?: string | null;
  repoUrl?: string | null;
  branch?: string | null;
  targetDir?: string | null;
  setActive?: boolean;
  dryRun?: boolean;
}

export interface ConnectEngineReport {
  ok: boolean;
  engineId: string;
  action: string;
  repoPath: string;
  repoUrl: string | null;
  branch: string | null;
  active: boolean;
  dryRun: boolean;
  plannedCommands: string[];
  logTail: string[];
}

export interface DoctorCheckItem {
  id: string;
  ok: boolean;
  required: boolean;
  resolvedPath: string | null;
  detail: string;
}

export interface RecompDoctorReport {
  readyForIngest: boolean;
  readyForSurvey: boolean;
  readyForPack: boolean;
  readyForDiagnose: boolean;
  hasTitleKeysBeside: boolean;
  items: DoctorCheckItem[];
  warnings: string[];
}

export interface ProbedTitle {
  filePath: string;
  titleId: string;
  appId: string;
  kind: string;
  version: number;
  name: string;
  publisher: string;
}

export interface ProbedAppGroup {
  appId: string;
  name: string;
  hasBase: boolean;
  latestUpdateVersion: number | null;
  dlcCount: number;
  entries: ProbedTitle[];
}

export interface RecompProbeReport {
  ok: boolean;
  totalEntries: number;
  groups: ProbedAppGroup[];
  rawOutput: string;
  warnings: string[];
}

export interface RecompIngestOptions {
  inputs: string[];
  outDir: string;
  baseTitleId: string | null;
  extractFirmwareFonts: boolean;
  dryRun: boolean;
}

export interface RecompIngestReport {
  ok: boolean;
  dryRun: boolean;
  baseTitleId: string | null;
  nupPath: string;
  exefsDir: string;
  firmwareFontsDir: string | null;
  extractedModules: string[];
  mainBuildId16: string | null;
  dumpReport: DumpReport | null;
  plannedCommands: string[];
  notes: string[];
  warnings: string[];
}

export interface RecompSurveyOptions {
  workOrExefsDir: string;
  referenceExefsDir: string | null;
  dryRun: boolean;
}

export interface SurveyChecklistItem {
  area: string;
  status: string;
  summary: string;
  nextHint: string;
}

export interface RecompSurveyReport {
  ok: boolean;
  dryRun: boolean;
  exefsDir: string;
  summaryJsonPath: string | null;
  insnCounts: Record<string, number>;
  symsSummary: string[];
  loaderSummary: string[];
  profileGuessLines: string[];
  checklist: SurveyChecklistItem[];
  plannedCommands: string[];
  warnings: string[];
}

export interface RecompBuildImporterOptions {
  buildDir: string | null;
  dryRun: boolean;
}

export interface RecompBuildImporterReport {
  ok: boolean;
  dryRun: boolean;
  generator: string | null;
  buildDir: string;
  binaryPath: string | null;
  plannedCommands: string[];
  notes: string[];
  warnings: string[];
}

export interface RecompPortUpdateOptions {
  oldExefsDir: string;
  newExefsDir: string;
  projectDir: string;
  versionLabel: string | null;
  dryRun: boolean;
}

export interface PortedOffsetItem {
  id: string;
  kind: string;
  oldOffset: number;
  newOffset: number | null;
  method: string;
  detail: string;
}

export interface RecompPortUpdateReport {
  ok: boolean;
  dryRun: boolean;
  oldBuildId16: string | null;
  newBuildId16: string | null;
  portedItems: PortedOffsetItem[];
  patchesAfter: PatchesCheckReport;
  buildTomlSnippet: string;
  plannedCommands: string[];
  warnings: string[];
}

export interface RecompPackOptions {
  inputs: string[];
  nupOut: string | null;
  updateVersion: number | null;
  anyVersion: boolean;
  codeOnly: boolean;
  dryRun: boolean;
}

export interface RecompPackReport {
  ok: boolean;
  dryRun: boolean;
  exitCode: number;
  packPath: string | null;
  plannedCommands: string[];
  redLines: string[];
  logTail: string[];
}

export interface RecompDiagnoseOptions {
  logPath: string;
  logcatPath: string | null;
  exitInfoPath: string | null;
  tailLines: number;
}

export interface DiagnoseAction {
  area: string;
  action: string;
  reason: string;
}

export interface RecompDiagnoseReport {
  ok: boolean;
  stageNumber: number | null;
  stageName: string | null;
  verdictKind: string;
  verdictLabel: string;
  verdictSentence: string | null;
  verdictRule: string | null;
  verdictCause: string | null;
  verdictDoc: string | null;
  crashText: string | null;
  firstGameFrame: string | null;
  symptoms: string[];
  errorGroupCount: number;
  recommendedActions: DiagnoseAction[];
  digest: Record<string, unknown>;
}

export interface RecompStageState {
  id: string;
  title: string;
  status: string;
  detail: string;
  commandHint: string;
}

export interface RecompGuideReport {
  currentStage: string;
  nextCommand: string;
  nextMcpTool: string;
  stages: RecompStageState[];
}

export interface EngineHoldSpec {
  gate: string;
  reason: string;
}

export interface RuntimeConfigDoc {
  present: boolean;
  engineFamily: string;
  enginePreset: string | null;
  memMode: string | null;
  appPoolBytes: number | null;
  heapSizeBytes: number | null;
  stackSizeKb: number | null;
  spinBudgetUs: number | null;
  policiesGpu: Record<string, string>;
  policiesNvn: Record<string, string>;
  policiesHost: Record<string, string>;
  policiesPower: Record<string, string>;
  driverOverrides: Record<string, Record<string, string>>;
  legacyEnv: Record<string, string>;
  engineBaseline: number | null;
  engineHolds: EngineHoldSpec[];
}

export interface RuntimeSaveReport {
  ok: boolean;
  runtimePath: string;
  manifestPath: string;
  manifestUpdated: boolean;
  toml: string;
}

export interface PatchCheckItem {
  id: string | null;
  kind: string;
  opName: string;
  module: string;
  siteDesc: string;
  resolvedOffset: number | null;
  status: string;
  expectedHex: string | null;
  actualHex: string | null;
  detail: string;
}

export interface PatchesCheckReport {
  present: boolean;
  valid: boolean;
  parseError: string | null;
  typedOpCount: number;
  rawCutCount: number;
  dumpChecked: boolean;
  matchedCount: number;
  failedCount: number;
  items: PatchCheckItem[];
  rawToml: string;
}

export interface TargetInfo {
  id: string;
  name: string;
  extension: string;
  domain?: string;
  description: string;
  canExport: boolean;
  canVerify: boolean;
}

export interface StudioProjectInfo {
  projectDir: string;
  manifestPath: string;
  sourceFormat: string;
  id: string;
  titleId: string;
  name: string;
  version: string;
  engine: string;
  romfsMarker: string | null;
  builds: string[];
  hasDisplayConfig: boolean;
  displayConfigPath: string | null;
  seedsDir: string;
  contentRecipes: string[];
  /** The project's dump on this computer, checked on open. Older backends leave it out. */
  dump?: DumpLink;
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

export interface AbiHoldInfo {
  gate: string;
  reason: string;
}

export interface VerifyAbiSummary {
  coreApi: number | null;
  minApp: string | null;
  profileSchema: number | null;
  shaderChain: number | null;
  engineBaseline: number | null;
  engineHolds: AbiHoldInfo[];
}

export interface VerifyRuntimeSummary {
  hasRuntimeConfig: boolean;
  engineFamily: string | null;
  preset: string | null;
  driverOverrideBackends: string[];
  legacyEnvCount: number;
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
  tempCAvg?: number | null;
  tempCPeak?: number | null;
  powerWAvg?: number | null;
  cpuFrameMs?: number | null;
  gpuFrameMs?: number | null;
  ramPeakMb?: number | null;
  ramDriftMbPerMin?: number | null;
  renderPassesAvg?: number | null;
}

export interface CertificateInfo {
  present: boolean;
  format: string | null;
  delegatedKeyId: string | null;
  delegatedPubkeyHex: string | null;
  role: string | null;
  scopeTitleIds: string[];
  validFrom: string | null;
  expiresAt: string | null;
  signedByRootKeyId: string | null;
  rootTrusted: boolean | null;
  revoked: boolean;
  dateValid: boolean | null;
  validAtDate: string | null;
  errors: string[];
}

export interface CompileProfileReport {
  ok: boolean;
  runtimePath: string;
  outputPath: string | null;
  written: boolean;
  byteLen: number;
  sha256: string;
  magic: string;
  formatVersion: number;
  engineFamily: string;
  memMode: string;
  spinBudgetUs: number;
  driverOverrideCount: number;
  legacyEnvCount: number;
}

export interface VerifySignatureSummary {
  present: boolean;
  status: string;
  signers: string[];
  keyIds: string[];
  delegatedByRoot?: string | null;
  delegationRole?: string | null;
  certificate?: CertificateInfo | null;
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
  verify(
    path: string,
    dump: string | null,
    trust: string | null,
    rootKey?: string | null,
    revoked?: string | null,
    atDate?: string | null,
  ): Promise<UniversalVerifyReport>;
  exportProject(
    target: string,
    projectDir: string,
    outputPath: string,
    dryRun: boolean,
  ): Promise<UniversalExportReport>;
  exportSignedProject(
    target: string,
    projectDir: string,
    outputPath: string,
    keyId: string,
    dryRun: boolean,
    certPath?: string | null,
  ): Promise<UniversalExportReport>;
  inspectCert(
    certPath: string,
    rootKey?: string | null,
    revoked?: string | null,
    atDate?: string | null,
  ): Promise<CertificateInfo>;
  compileProfile(projectDir: string, outputPath?: string | null): Promise<CompileProfileReport>;
  openProject(projectDir: string): Promise<StudioProjectInfo>;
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
  dumpInspect(dumpDir: string): Promise<DumpReport>;
  initProject(
    dumpDir: string,
    projectDir: string,
    name: string | null,
    targets: string[],
    version: string | null,
    force: boolean,
  ): Promise<ProjectInitReport>;
  adbStatus(adb: string | null): Promise<StudioAdbStatus>;
  labDiscover(adb: string | null): Promise<StudioLabDiscoveryReport>;
  labValidateTarget(adb: string | null, targetId: string): Promise<TargetValidation>;
  labPush(
    adb: string | null,
    targetId: string,
    artifactPath: string,
    dryRun: boolean,
  ): Promise<LabPushReport>;
  labPullSeeds(
    adb: string | null,
    targetId: string,
    titleId: string,
    outDir: string,
    dryRun: boolean,
  ): Promise<LabPullReport>;
  labSmoke(
    adb: string | null,
    targetId: string,
    titleId: string,
    aspects: string[],
    seconds: number | null,
    outDir: string | null,
    dryRun: boolean,
  ): Promise<SmokeReport>;
  dumpLinkSet(projectDir: string, dumpDir: string): Promise<StudioProjectInfo>;
  dumpLinkClear(projectDir: string): Promise<StudioProjectInfo>;
  readImage(path: string): Promise<string>;
  compatAddReport(projectDir: string, report: DeviceReportDraft): Promise<string>;
  runtimeLoad(projectDir: string): Promise<RuntimeConfigDoc>;
  runtimeSave(projectDir: string, config: RuntimeConfigDoc): Promise<RuntimeSaveReport>;
  patchesCheck(projectDir: string, dumpDir: string | null): Promise<PatchesCheckReport>;
  patchesSave(projectDir: string, tomlText: string, dumpDir: string | null): Promise<PatchesCheckReport>;
  recompEnvGet(): Promise<RecompEnvConfig>;
  recompEnvSet(env: RecompEnvConfig): Promise<RecompEnvConfig>;
  recompEngines(): Promise<EngineDescriptor[]>;
  recompConnectEngine(opts: ConnectEngineOptions): Promise<ConnectEngineReport>;
  toolchainStatus(): Promise<ToolchainStatus>;
  toolchainInstall(engineId: string | null): Promise<ToolchainInstallResult>;
  toolchainCancel(): Promise<boolean>;
  recompDoctor(): Promise<RecompDoctorReport>;
  recompBuildImporter(opts: RecompBuildImporterOptions): Promise<RecompBuildImporterReport>;
  recompProbe(inputs: string[]): Promise<RecompProbeReport>;
  recompIngest(opts: RecompIngestOptions): Promise<RecompIngestReport>;
  recompSurvey(opts: RecompSurveyOptions): Promise<RecompSurveyReport>;
  recompPack(opts: RecompPackOptions): Promise<RecompPackReport>;
  recompPortUpdate(opts: RecompPortUpdateOptions): Promise<RecompPortUpdateReport>;
  recompDiagnose(opts: RecompDiagnoseOptions): Promise<RecompDiagnoseReport>;
  recompNext(projectDir: string | null, workDir: string | null): Promise<RecompGuideReport>;
}

/** One button of a problem: a stable id the screen wires to an action, and its label. */
export interface ProblemAction {
  id: string;
  label: string;
}

/** An error as Kit Studio shows it (app/core/src/problem.rs). */
export interface Problem {
  code: string;
  title: string;
  fix: string;
  actions: ProblemAction[];
  severity: 'warn' | 'blocker';
  /** The Kit Studio step it belongs to, if any. */
  step: StudioSubView | null;
  /** The error's own text, for a bug report. */
  detail: string;
}

export type DumpLinkState = 'unlinked' | 'linked' | 'missing' | 'other_build' | 'other_title';

/** The project's dump on this computer (app/core/src/dump_link.rs); never stored in the project. */
export interface DumpLink {
  state: DumpLinkState;
  path: string | null;
  titleId: string | null;
  mainBuild: string | null;
  matchedVersion: string | null;
  problem: Problem | null;
}

/** A device test result the creator confirms before it is appended to compat.toml. */
export interface DeviceReportDraft {
  device: string;
  soc?: string | null;
  gpu?: string | null;
  driver?: string | null;
  gameVersion: string;
  kitVersion?: string | null;
  appVersion?: string | null;
  status: string;
  fpsAvg?: number | null;
  fpsP1?: number | null;
  tempCAvg?: number | null;
  tempCPeak?: number | null;
  powerWAvg?: number | null;
  cpuFrameMs?: number | null;
  gpuFrameMs?: number | null;
  ramPeakMb?: number | null;
  ramDriftMbPerMin?: number | null;
  renderPassesAvg?: number | null;
  screenShape?: string | null;
  testedOn?: string | null;
  notes?: string | null;
}

export interface DumpModuleInfo {
  name: string;
  size: number;
  isNso: boolean;
  headerValid: boolean;
  uncompressed: boolean;
  flags: number | null;
  buildIdShort: string | null;
  buildId16: string | null;
  buildId32: string | null;
  issues: string[];
}

export interface RomfsSummary {
  present: boolean;
  fileCount: number;
  dirCount: number;
  totalBytes: number;
  truncated: boolean;
  engineHint: string | null;
  markers: string[];
  sampleFiles: string[];
}

export interface DumpReport {
  path: string;
  titleId: string | null;
  mainBuildIdShort: string | null;
  mainBuildId16: string | null;
  mainBuildId32: string | null;
  exefsPresent: boolean;
  modules: DumpModuleInfo[];
  romfs: RomfsSummary;
  warnings: string[];
}

export interface ProjectInitReport {
  ok: boolean;
  projectDir: string;
  manifestPath: string;
  titleId: string;
  builds: string[];
  targets: string[];
  createdFiles: string[];
  warnings: string[];
}

export interface StudioAdbStatus {
  found: boolean;
  path: string | null;
  managed: boolean;
  looked: string[];
}

export type LabTargetKind = 'android-adb' | 'desktop-local';

export interface SaveIsolation {
  envVar: string;
  strategy: string;
  isolated: boolean;
  savePathHint: string | null;
}

export interface LabTarget {
  id: string;
  kind: LabTargetKind;
  label: string;
  target: string;
  serial: string | null;
  arch: string;
  usable: boolean;
  reason: string | null;
  saveIsolation: SaveIsolation;
  metadata: Record<string, string>;
}

export interface TargetValidation {
  targetId: string;
  kind: LabTargetKind;
  allowed: boolean;
  saveIsolation: SaveIsolation;
  note: string;
  /** True only when the target was found and checked on a device or as a local runtime. */
  checkedOnDevice?: boolean;
}

export interface StudioLabDiscoveryReport {
  adb: StudioAdbStatus;
  targets: LabTarget[];
  diagnostics: string[];
}

export interface LabPushReport {
  ok: boolean;
  targetId: string;
  kind: LabTargetKind;
  artifactPath: string;
  artifactKind: string;
  sha256: string;
  bytes: number;
  destination: string;
  dryRun: boolean;
  pushed: boolean;
  saveIsolation: SaveIsolation;
  note: string;
}

export interface PulledSeedFile {
  name: string;
  remotePath: string;
  localPath: string;
  sha256: string;
  bytes: number;
  status: string;
}

export interface LabPullReport {
  ok: boolean;
  targetId: string;
  kind: LabTargetKind;
  titleId: string;
  outDir: string;
  dryRun: boolean;
  files: PulledSeedFile[];
  pulledCount: number;
  skippedCount: number;
  note: string;
}

export interface SmokeAspectRun {
  aspect: string;
  started: boolean;
  stopped: boolean;
  durationSecs: number;
  fpsSamples: number[];
  fpsAvg: number | null;
  fpsP1: number | null;
  tempCAvg?: number | null;
  tempCPeak?: number | null;
  powerWAvg?: number | null;
  cpuFrameMs?: number | null;
  gpuFrameMs?: number | null;
  ramPeakMb?: number | null;
  ramDriftMbPerMin?: number | null;
  renderPassesAvg?: number | null;
  missingShaders: string[];
  errorLines: string[];
  screenshotPath: string | null;
  logExcerpt: string[];
}

export interface SmokeReport {
  ok: boolean;
  targetId: string;
  titleId: string;
  dryRun: boolean;
  saveIsolated: boolean;
  envRestored: boolean;
  runs: SmokeAspectRun[];
  plannedCommands: string[];
  warnings: string[];
}
