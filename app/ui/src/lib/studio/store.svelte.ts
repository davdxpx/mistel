import { inTauri, status } from '$lib/status.svelte';
import { toasts } from '$lib/toasts.svelte';
import { studioError, studioProblem, tauriStudio } from './api';
import {
  buildRecipeDraftPreview,
  exportableTargets,
  joinPath,
  kitTargets,
  normalizeInsetsInput,
  parseFeaturesInput,
  parseSmokeSeconds,
  type RecipeDraftPreview,
} from './model';
import { insetsToText } from './model';
import type {
  CertificateInfo,
  CompileProfileReport,
  ContentApplyReport,
  ConnectEngineOptions,
  ConnectEngineReport,
  DeviceReportDraft,
  DumpLink,
  EngineDescriptor,
  Problem,
  SafeInsets,
  ContentListReport,
  ContentMergeReport,
  DisplayPlanReport,
  DumpReport,
  KitDiffReport,
  LabPullReport,
  LabPushReport,
  LabTarget,
  OperationMode,
  PatchesCheckReport,
  ProjectInitReport,
  RecipeLayer,
  RecipeSaveReport,
  RecompBuildImporterReport,
  RecompDiagnoseReport,
  RecompDoctorReport,
  RecompEnvConfig,
  RecompGuideReport,
  RecompIngestReport,
  RecompPackReport,
  RecompPortUpdateReport,
  RecompProbeReport,
  RecompSurveyReport,
  RuntimeConfigDoc,
  RuntimeSaveReport,
  SmokeReport,
  StudioAdbStatus,
  StudioBackend,
  StudioProjectInfo,
  StudioSubView,
  TargetInfo,
  TargetValidation,
  ToolchainProgress,
  ToolchainStatus,
  UniversalExportReport,
  UniversalVerifyReport,
} from './types';

function optText(value: string): string | null {
  const trimmed = value.trim();
  return trimmed.length > 0 ? trimmed : null;
}

export class StudioStore {
  #api: StudioBackend;
  #targetsPromise: Promise<void> | null = null;
  #verifySeq = 0;
  #exportSeq = 0;
  #diffSeq = 0;
  #listSeq = 0;
  #contentSeq = 0;
  #saveSeq = 0;
  #displaySeq = 0;
  #dumpSeq = 0;
  #initSeq = 0;
  #openSeq = 0;
  #labSeq = 0;
  #validateSeq = 0;
  #pushSeq = 0;
  #smokeSeq = 0;
  #profileSeq = 0;
  #compileSeq = 0;
  #certSeq = 0;
  #patchesSeq = 0;
  #recompSeq = 0;
  #pullSeq = 0;

  subView = $state<StudioSubView>('recomp');

  // Shared Kit Studio project context across steps
  activeProject = $state<StudioProjectInfo | null>(null);
  openProjectBusy = $state(false);
  openProjectError = $state<string | null>(null);
  rehearseMode = $state(true);

  /** The problem each step shows in place, from the last failed command of that step. */
  problems = $state<Partial<Record<StudioSubView, Problem>>>({});
  /** Device steps touch the device only after one confirmation per session. */
  liveConfirmed = $state(false);
  /** The first signed export of a session asks first. */
  signConfirmed = $state(false);
  /** The confirmation shown now, if any. */
  pendingConfirm = $state<'live' | 'sign' | null>(null);

  // Lab history: every live smoke run, newest last, for pictures and before/after.
  labRuns = $state<SmokeReport[]>([]);
  labRunIndex = $state(-1);
  labPassIndex = $state(0);
  labView = $state<'shot' | 'grid' | 'compare' | 'loop'>('shot');
  labImages = $state<Record<string, string>>({});
  compatDraft = $state<DeviceReportDraft | null>(null);
  compatBusy = $state(false);
  compatAdded = $state<string | null>(null);
  dumpBusy2 = $state(false);

  // Init sub-view (Dump inspect -> Kit Project scaffold)
  initDumpDir = $state('');
  initProjectDir = $state('');
  initName = $state('');
  initVersion = $state('1.0.0');
  initTargets = $state<string[]>(['peanuts']);
  initForce = $state(false);
  dumpBusy = $state(false);
  dumpReport = $state<DumpReport | null>(null);
  dumpError = $state<string | null>(null);
  initBusy = $state(false);
  initReport = $state<ProjectInitReport | null>(null);
  initError = $state<string | null>(null);

  // Device Lab sub-view (ADB status, target verification, safe push, smoke, seed pull)
  labAdb = $state<StudioAdbStatus | null>(null);
  labTargets = $state<LabTarget[]>([]);
  labDiagnostics = $state<string[]>([]);
  labSelectedTargetId = $state('');
  labDiscovering = $state(false);
  labError = $state<string | null>(null);

  labValidation = $state<TargetValidation | null>(null);
  labValidating = $state(false);
  labValidationError = $state<string | null>(null);

  labArtifactPath = $state('');
  labPushing = $state(false);
  labPushReport = $state<LabPushReport | null>(null);
  labPushError = $state<string | null>(null);

  labTitleId = $state('');
  labSmokeAspects = $state<string[]>(['16:9', '20:9']);
  labSmokeSeconds = $state('20');
  labSmokeOutDir = $state('');
  labSmoking = $state(false);
  labSmokeReport = $state<SmokeReport | null>(null);
  labSmokeError = $state<string | null>(null);

  labSeedsOut = $state('');
  labPulling = $state(false);
  labPullReport = $state<LabPullReport | null>(null);
  labPullError = $state<string | null>(null);

  // Target registry
  targets = $state<TargetInfo[]>([]);
  targetsLoading = $state(false);
  targetsError = $state<string | null>(null);

  // Verify sub-view
  verifyPath = $state('');
  verifyDump = $state('');
  verifyTrust = $state('');
  verifyRootKey = $state('');
  verifyRevoked = $state('');
  verifyDate = $state('');
  verifying = $state(false);
  verifyReport = $state<UniversalVerifyReport | null>(null);
  verifyError = $state<string | null>(null);

  // Export & Diff sub-view
  projectDir = $state('');
  exportTarget = $state('');
  exportKeyId = $state('');
  exportCertPath = $state('');
  exportCertInfo = $state<CertificateInfo | null>(null);
  exportCertBusy = $state(false);
  exportCertError = $state<string | null>(null);
  exportOutput = $state('');
  exporting = $state(false);
  exportReport = $state<UniversalExportReport | null>(null);
  exportError = $state<string | null>(null);

  diffOldPath = $state('');
  diffNewPath = $state('');
  diffing = $state(false);
  diffReport = $state<KitDiffReport | null>(null);
  diffError = $state<string | null>(null);

  // Content & Display sub-view: Content recipes
  contentPath = $state('');
  contentInner = $state('');
  contentListing = $state(false);
  contentListReport = $state<ContentListReport | null>(null);
  contentListError = $state<string | null>(null);

  recipePaths = $state<string[]>([]);
  featureToggles = $state<string[]>([]);
  featuresInput = $state('');
  locale = $state('en');
  contentOutput = $state('');
  contentBusy = $state(false);
  contentMergeReport = $state<ContentMergeReport | null>(null);
  contentApplyReport = $state<ContentApplyReport | null>(null);
  contentError = $state<string | null>(null);

  // Content & Display sub-view: Visual content editor & recipe draft
  contentSearch = $state('');
  contentEdits = $state<Record<string, string>>({});
  draftId = $state('custom-content-patch');
  draftLayer = $state<RecipeLayer>('kit_content');
  draftWhen = $state('');
  draftLocale = $state('en');
  draftPinExpect = $state(true);
  saveBusy = $state(false);
  saveError = $state<string | null>(null);
  lastSavedRecipe = $state<RecipeSaveReport | null>(null);

  // Content & Display sub-view: Native Screen Fill
  screenTomlPath = $state('');
  aspect = $state('20:9');
  displayMode = $state<OperationMode>('handheld');
  insetsText = $state('');
  insets = $state<SafeInsets>({ left: 0, top: 0, right: 0, bottom: 0 });
  panesJsonPath = $state('');
  displayBlytPath = $state('');
  displayBusy = $state(false);
  displayReport = $state<DisplayPlanReport | null>(null);
  displayError = $state<string | null>(null);

  // Profile sub-view: Runtime config, engine baseline, and typed patches
  runtimeDoc = $state<RuntimeConfigDoc | null>(null);
  runtimeBusy = $state(false);
  runtimeSaved = $state<RuntimeSaveReport | null>(null);
  runtimeError = $state<string | null>(null);
  profileCompileReport = $state<CompileProfileReport | null>(null);
  profileCompiling = $state(false);
  profileCompileError = $state<string | null>(null);

  patchesToml = $state('format = "patch-ops/1"\n');
  patchesReport = $state<PatchesCheckReport | null>(null);
  patchesBusy = $state(false);
  patchesError = $state<string | null>(null);

  // Recomp sub-view: Local toolchain, Switch container ingest, survey, pack, log diagnosis & guide
  recompEnv = $state<RecompEnvConfig>({
    activeEngine: 'peanuts',
    peanutsRepo: null,
    prodKeys: null,
    firmware: null,
    python: null,
    nximportCli: null,
    workRoot: null,
    toolchainDir: null,
    engines: {},
  });
  recompEngines = $state<EngineDescriptor[]>([]);
  recompConnectReport = $state<ConnectEngineReport | null>(null);
  recompConnecting = $state(false);
  toolchainStatus = $state<ToolchainStatus | null>(null);
  toolchainInstalling = $state(false);
  toolchainProgress = $state<ToolchainProgress | null>(null);
  toolchainLog = $state<string[]>([]);
  toolchainError = $state<string | null>(null);
  setupDismissed = $state(false);
  recompDoctorReport = $state<RecompDoctorReport | null>(null);
  recompInputs = $state<string[]>([]);
  recompWorkDir = $state('');
  recompBaseTitleId = $state('');
  recompExtractFonts = $state(true);
  recompAnyVersion = $state(false);
  recompCodeOnly = $state(false);
  recompLogPath = $state('');
  recompLogcatPath = $state('');
  recompBusy = $state(false);
  recompError = $state<string | null>(null);
  recompProbeReport = $state<RecompProbeReport | null>(null);
  recompBuildImporterReport = $state<RecompBuildImporterReport | null>(null);
  recompIngestReport = $state<RecompIngestReport | null>(null);
  recompSurveyReport = $state<RecompSurveyReport | null>(null);
  recompPackReport = $state<RecompPackReport | null>(null);
  recompOldExefsDir = $state('');
  recompNewExefsDir = $state('');
  recompPortVersion = $state('');
  recompPortReport = $state<RecompPortUpdateReport | null>(null);
  recompDiagnoseReport = $state<RecompDiagnoseReport | null>(null);
  recompGuide = $state<RecompGuideReport | null>(null);

  constructor(api: StudioBackend = tauriStudio) {
    this.#api = api;
  }

  async loadTargets(force = false): Promise<void> {
    if (!force && this.#targetsPromise) return this.#targetsPromise;
    this.targetsLoading = true;
    const p = this.#doLoadTargets().finally(() => {
      this.targetsLoading = false;
      if (this.#targetsPromise === p) this.#targetsPromise = null;
    });
    this.#targetsPromise = p;
    return p;
  }

  async #doLoadTargets(): Promise<void> {
    try {
      const list = await this.#api.targets();
      this.targets = list;
      this.targetsError = null;
      const kits = kitTargets(list);
      const canExp = kits.length ? kits : exportableTargets(list);
      if (!canExp.some((t) => t.id === this.exportTarget)) {
        this.exportTarget = canExp[0]?.id ?? '';
      }
    } catch (e) {
      this.targetsError = studioError(e);
    }
  }

  async verify(): Promise<UniversalVerifyReport | null> {
    const path = this.verifyPath.trim();
    if (!path) {
      this.verifyError = 'Choose a .pnk, .mnmf, or .mncf file to verify.';
      return null;
    }
    const seq = ++this.#verifySeq;
    this.verifying = true;
    this.verifyError = null;
    try {
      const report = await this.#api.verify(
        path,
        optText(this.verifyDump),
        optText(this.verifyTrust),
        optText(this.verifyRootKey),
        optText(this.verifyRevoked),
        optText(this.verifyDate),
      );
      if (seq !== this.#verifySeq) return null;
      this.verifyReport = report;
      return report;
    } catch (e) {
      if (seq !== this.#verifySeq) return null;
      this.verifyReport = null;
      this.verifyError = studioError(e);
      this.#noteProblem(e, 'verify');
      return null;
    } finally {
      if (seq === this.#verifySeq) this.verifying = false;
    }
  }

  async exportProject(dryRun: boolean): Promise<UniversalExportReport | null> {
    const projectDir = this.projectDir.trim();
    const target = this.exportTarget.trim();
    const outputPath = this.exportOutput.trim();
    if (!projectDir) {
      this.exportError = 'Choose a project folder with mistel.toml or kit.toml.';
      return null;
    }
    if (!target) {
      this.exportError = 'Choose an export target.';
      return null;
    }
    if (!dryRun && !outputPath) {
      this.exportError = 'Choose an output file path before exporting.';
      return null;
    }
    const seq = ++this.#exportSeq;
    this.exporting = true;
    this.exportError = null;
    try {
      const report = await this.#api.exportProject(target, projectDir, outputPath, dryRun);
      if (seq !== this.#exportSeq) return null;
      this.exportReport = report;
      if (report.written) {
        toasts.show(`Exported unsigned .${report.extension} archive`, 'ok');
      } else {
        toasts.show(`Project check passed for .${report.extension}`, 'ok');
      }
      return report;
    } catch (e) {
      if (seq !== this.#exportSeq) return null;
      this.exportReport = null;
      this.exportError = studioError(e);
      this.#noteProblem(e, 'export');
      return null;
    } finally {
      if (seq === this.#exportSeq) this.exporting = false;
    }
  }

  async exportSignedProject(dryRun: boolean): Promise<UniversalExportReport | null> {
    const projectDir = this.projectDir.trim();
    const target = this.exportTarget.trim();
    const outputPath = this.exportOutput.trim();
    const keyId = this.exportKeyId.trim();
    if (!projectDir) {
      this.exportError = 'Choose a kit project folder with mistel.toml or kit.toml.';
      return null;
    }
    if (!target) {
      this.exportError = 'Choose a kit export target.';
      return null;
    }
    if (!keyId) {
      this.exportError = 'Choose a signing key first (or export unsigned).';
      return null;
    }
    if (!dryRun && !outputPath) {
      this.exportError = 'Choose an output file path before exporting.';
      return null;
    }
    const seq = ++this.#exportSeq;
    this.exporting = true;
    this.exportError = null;
    try {
      const report = await this.#api.exportSignedProject(
        target,
        projectDir,
        outputPath,
        keyId,
        dryRun,
        optText(this.exportCertPath),
      );
      if (seq !== this.#exportSeq) return null;
      this.exportReport = report;
      if (report.written) {
        toasts.show(`Exported signed .${report.extension} archive`, 'ok');
      } else {
        toasts.show(`Signed project check passed for .${report.extension}`, 'ok');
      }
      return report;
    } catch (e) {
      if (seq !== this.#exportSeq) return null;
      this.exportReport = null;
      this.exportError = studioError(e);
      this.#noteProblem(e, 'export');
      return null;
    } finally {
      if (seq === this.#exportSeq) this.exporting = false;
    }
  }

  async inspectExportCert(): Promise<CertificateInfo | null> {
    const certPath = this.exportCertPath.trim();
    if (!certPath) {
      this.exportCertInfo = null;
      this.exportCertError = 'Choose a kit.cert delegation certificate first.';
      return null;
    }
    const seq = ++this.#certSeq;
    this.exportCertBusy = true;
    this.exportCertError = null;
    try {
      const info = await this.#api.inspectCert(
        certPath,
        optText(this.verifyRootKey),
        optText(this.verifyRevoked),
        optText(this.verifyDate),
      );
      if (seq !== this.#certSeq) return null;
      this.exportCertInfo = info;
      return info;
    } catch (e) {
      if (seq !== this.#certSeq) return null;
      this.exportCertInfo = null;
      this.exportCertError = studioError(e);
      return null;
    } finally {
      if (seq === this.#certSeq) this.exportCertBusy = false;
    }
  }

  clearExportCert(): void {
    ++this.#certSeq;
    this.exportCertPath = '';
    this.exportCertInfo = null;
    this.exportCertError = null;
    this.exportCertBusy = false;
  }

  async diff(): Promise<KitDiffReport | null> {
    const oldPath = this.diffOldPath.trim();
    const newPath = this.diffNewPath.trim();
    if (!oldPath || !newPath) {
      this.diffError = 'Choose both an older .pnk file and a newer .pnk file to compare.';
      return null;
    }
    const seq = ++this.#diffSeq;
    this.diffing = true;
    this.diffError = null;
    try {
      const report = await this.#api.diff(oldPath, newPath);
      if (seq !== this.#diffSeq) return null;
      this.diffReport = report;
      return report;
    } catch (e) {
      if (seq !== this.#diffSeq) return null;
      this.diffReport = null;
      this.diffError = studioError(e);
      this.#noteProblem(e, 'export');
      return null;
    } finally {
      if (seq === this.#diffSeq) this.diffing = false;
    }
  }

  async inspectContent(innerOverride?: string | null): Promise<ContentListReport | null> {
    const path = this.contentPath.trim();
    if (!path) {
      this.contentListError = 'Choose a .msbt, .sarc, .szs, .json, or .ini file from your dump.';
      return null;
    }
    if (innerOverride !== undefined) {
      this.contentInner = innerOverride ?? '';
    }
    const seq = ++this.#listSeq;
    this.contentListing = true;
    this.contentListError = null;
    try {
      const report = await this.#api.contentList(path, optText(this.contentInner));
      if (seq !== this.#listSeq) return null;
      this.contentListReport = report;
      this.contentEdits = {};
      this.contentSearch = '';
      this.saveError = null;
      return report;
    } catch (e) {
      if (seq !== this.#listSeq) return null;
      this.contentListReport = null;
      this.contentListError = studioError(e);
      this.#noteProblem(e, 'content');
      return null;
    } finally {
      if (seq === this.#listSeq) this.contentListing = false;
    }
  }

  setEntryEdit(key: string, value: string): void {
    const original = this.contentListReport?.entries[key];
    const next = { ...this.contentEdits };
    if (original !== undefined && value === original) {
      delete next[key];
    } else {
      next[key] = value;
    }
    this.contentEdits = next;
    this.saveError = null;
  }

  resetEntryEdit(key: string): void {
    if (!Object.prototype.hasOwnProperty.call(this.contentEdits, key)) return;
    const next = { ...this.contentEdits };
    delete next[key];
    this.contentEdits = next;
    this.saveError = null;
  }

  resetAllEdits(): void {
    this.contentEdits = {};
    this.saveError = null;
  }

  get recipePreview(): RecipeDraftPreview {
    return buildRecipeDraftPreview(
      {
        id: this.draftId,
        layer: this.draftLayer,
        when: this.draftWhen,
        locale: this.draftLocale,
        pinExpect: this.draftPinExpect,
      },
      this.contentListReport,
      this.contentEdits,
    );
  }

  async saveContentRecipe(outputPath: string): Promise<RecipeSaveReport | null> {
    const cleanOut = outputPath.trim();
    if (!cleanOut) {
      this.saveError = 'Choose a .toml output path for the recipe.';
      return null;
    }
    const preview = this.recipePreview;
    if (!preview.draft) {
      this.saveError = preview.error ?? 'Edit at least one entry before saving a recipe.';
      return null;
    }
    const seq = ++this.#saveSeq;
    this.saveBusy = true;
    this.saveError = null;
    try {
      const report = await this.#api.contentSaveRecipe(cleanOut, preview.draft, optText(this.contentPath));
      if (seq !== this.#saveSeq) return null;
      this.lastSavedRecipe = report;
      this.addRecipes([report.outputPath || cleanOut]);
      toasts.show(
        `Saved recipe (${report.entryCount} ${report.entryCount === 1 ? 'entry' : 'entries'})`,
        'ok',
      );
      return report;
    } catch (e) {
      if (seq !== this.#saveSeq) return null;
      this.saveError = studioError(e);
      this.#noteProblem(e, 'content');
      return null;
    } finally {
      if (seq === this.#saveSeq) this.saveBusy = false;
    }
  }

  addRecipes(paths: string[]): void {
    const next = [...this.recipePaths];
    for (const raw of paths) {
      const p = raw.trim();
      if (p && !next.includes(p)) next.push(p);
    }
    this.recipePaths = next;
  }

  removeRecipe(path: string): void {
    this.recipePaths = this.recipePaths.filter((p) => p !== path);
  }

  toggleFeature(flag: string): void {
    const clean = flag.trim();
    if (!clean) return;
    if (this.featureToggles.includes(flag)) {
      this.featureToggles = this.featureToggles.filter((f) => f !== flag);
    } else {
      this.featureToggles = [...this.featureToggles, flag];
    }
  }

  get activeFeatures(): string[] {
    return parseFeaturesInput(this.featuresInput, this.featureToggles);
  }

  async previewContent(): Promise<ContentMergeReport | null> {
    const target = this.contentPath.trim();
    if (!target) {
      this.contentError = 'Choose a local content file first.';
      return null;
    }
    if (this.recipePaths.length === 0) {
      this.contentError = 'Add at least one recipe .toml file.';
      return null;
    }
    const seq = ++this.#contentSeq;
    this.contentBusy = true;
    this.contentError = null;
    this.contentApplyReport = null;
    try {
      const report = await this.#api.contentPreview(
        target,
        [...this.recipePaths],
        this.activeFeatures,
        optText(this.locale),
      );
      if (seq !== this.#contentSeq) return null;
      this.contentMergeReport = report;
      return report;
    } catch (e) {
      if (seq !== this.#contentSeq) return null;
      this.contentMergeReport = null;
      this.contentError = studioError(e);
      this.#noteProblem(e, 'content');
      return null;
    } finally {
      if (seq === this.#contentSeq) this.contentBusy = false;
    }
  }

  async applyContent(): Promise<ContentApplyReport | null> {
    const input = this.contentPath.trim();
    const output = this.contentOutput.trim();
    if (!input) {
      this.contentError = 'Choose a local content file first.';
      return null;
    }
    if (!output) {
      this.contentError = 'Choose a separate overlay output path.';
      return null;
    }
    if (this.recipePaths.length === 0) {
      this.contentError = 'Add at least one recipe .toml file.';
      return null;
    }
    const seq = ++this.#contentSeq;
    this.contentBusy = true;
    this.contentError = null;
    try {
      const report = await this.#api.contentApply(
        input,
        output,
        [...this.recipePaths],
        this.activeFeatures,
        optText(this.locale),
      );
      if (seq !== this.#contentSeq) return null;
      this.contentApplyReport = report;
      this.contentMergeReport = report.merge;
      toasts.show('Wrote merged content overlay file', 'ok');
      return report;
    } catch (e) {
      if (seq !== this.#contentSeq) return null;
      this.contentApplyReport = null;
      this.contentError = studioError(e);
      this.#noteProblem(e, 'content');
      return null;
    } finally {
      if (seq === this.#contentSeq) this.contentBusy = false;
    }
  }

  async planDisplay(): Promise<DisplayPlanReport | null> {
    const screenTomlPath = this.screenTomlPath.trim();
    const aspect = this.aspect.trim();
    const panes = optText(this.panesJsonPath);
    const blyt = optText(this.displayBlytPath);
    if (!screenTomlPath) {
      this.displayError = 'Choose a display/screen.toml file.';
      return null;
    }
    if (!aspect) {
      this.displayError = 'Enter or select a target aspect ratio.';
      return null;
    }
    if (panes && blyt) {
      this.displayError = 'Choose either UI panes JSON or a .bflyt layout, not both.';
      return null;
    }
    const seq = ++this.#displaySeq;
    this.displayBusy = true;
    this.displayError = null;
    try {
      const report = await this.#api.displayPlan(
        screenTomlPath,
        aspect,
        this.displayMode,
        normalizeInsetsInput(this.insetsText),
        panes,
        blyt,
      );
      if (seq !== this.#displaySeq) return null;
      this.displayReport = report;
      return report;
    } catch (e) {
      if (seq !== this.#displaySeq) return null;
      this.displayReport = null;
      this.displayError = studioError(e);
      this.#noteProblem(e, 'display');
      return null;
    } finally {
      if (seq === this.#displaySeq) this.displayBusy = false;
    }
  }

  toggleInitTarget(targetId: string): void {
    const clean = targetId.trim();
    if (!clean) return;
    if (this.initTargets.includes(clean)) {
      this.initTargets = this.initTargets.filter((t) => t !== clean);
    } else {
      this.initTargets = [...this.initTargets, clean];
    }
  }

  async inspectDump(): Promise<DumpReport | null> {
    const dumpDir = this.initDumpDir.trim();
    if (!dumpDir) {
      this.dumpError = 'Choose a local Switch dump folder (with exefs/ or romfs/).';
      return null;
    }
    const seq = ++this.#dumpSeq;
    this.dumpBusy = true;
    this.dumpError = null;
    try {
      const report = await this.#api.dumpInspect(dumpDir);
      if (seq !== this.#dumpSeq) return null;
      this.dumpReport = report;
      this.verifyDump = dumpDir;
      if (report.titleId && !this.labTitleId.trim()) {
        this.labTitleId = report.titleId;
      }
      if (!this.contentPath.trim() && report.romfs.sampleFiles.length) {
        const candidate = report.romfs.sampleFiles.find((p) => {
          const lower = p.toLowerCase();
          return lower.endsWith('.szs') || lower.endsWith('.msbt') || lower.endsWith('.byml') || lower.endsWith('.bgyml');
        });
        if (candidate) {
          this.contentPath = joinPath(dumpDir, 'romfs', candidate);
        }
      }
      return report;
    } catch (e) {
      if (seq !== this.#dumpSeq) return null;
      this.dumpReport = null;
      this.dumpError = studioError(e);
      this.#noteProblem(e, 'init');
      return null;
    } finally {
      if (seq === this.#dumpSeq) this.dumpBusy = false;
    }
  }

  #applyProjectContext(info: StudioProjectInfo): void {
    const switched = Boolean(this.activeProject && this.activeProject.projectDir !== info.projectDir);
    ++this.#compileSeq;
    this.profileCompileReport = null;
    this.profileCompiling = false;
    this.profileCompileError = null;
    this.runtimeSaved = null;
    ++this.#certSeq;
    this.exportCertInfo = null;
    this.exportCertError = null;
    this.exportCertBusy = false;
    if (switched) {
      this.exportCertPath = '';
      this.exportReport = null;
      this.exportError = null;
    }
    this.activeProject = info;
    this.projectDir = info.projectDir;
    this.initProjectDir = info.projectDir;
    if (info.displayConfigPath) {
      this.screenTomlPath = info.displayConfigPath;
    }
    if (info.titleId) {
      this.labTitleId = info.titleId;
    }
    this.labSeedsOut = info.seedsDir;
    if (info.contentRecipes.length) {
      this.addRecipes(info.contentRecipes);
    }
    this.#applyDumpLink();
  }

  async openProject(projectDirOverride?: string): Promise<StudioProjectInfo | null> {
    const targetDir = (projectDirOverride ?? this.projectDir).trim();
    if (!targetDir) {
      this.openProjectError = 'Choose a project folder with mistel.toml or kit.toml.';
      return null;
    }
    const seq = ++this.#openSeq;
    this.openProjectBusy = true;
    this.openProjectError = null;
    try {
      const info = await this.#api.openProject(targetDir);
      if (seq !== this.#openSeq) return null;
      this.#applyProjectContext(info);
      void this.loadProfile();
      toasts.show(`Loaded kit project ${info.name} (${info.titleId})`, 'ok');
      return info;
    } catch (e) {
      if (seq !== this.#openSeq) return null;
      this.openProjectError = studioError(e);
      this.#noteProblem(e, 'init');
      return null;
    } finally {
      if (seq === this.#openSeq) this.openProjectBusy = false;
    }
  }

  async initProject(): Promise<ProjectInitReport | null> {
    const dumpDir = this.initDumpDir.trim();
    const projectDir = this.initProjectDir.trim();
    if (!dumpDir) {
      this.initError = 'Choose a local Switch dump folder first.';
      return null;
    }
    if (!projectDir) {
      this.initError = 'Choose a destination project folder.';
      return null;
    }
    if (this.initTargets.length === 0) {
      this.initError = 'Select at least one kit target.';
      return null;
    }
    const seq = ++this.#initSeq;
    this.initBusy = true;
    this.initError = null;
    try {
      const report = await this.#api.initProject(
        dumpDir,
        projectDir,
        optText(this.initName),
        [...this.initTargets],
        optText(this.initVersion),
        this.initForce,
      );
      if (seq !== this.#initSeq) return null;
      this.initReport = report;
      const resolvedProj = report.projectDir || projectDir;
      this.projectDir = resolvedProj;
      this.verifyDump = dumpDir;
      this.screenTomlPath = joinPath(resolvedProj, 'display', 'screen.toml');
      if (report.titleId) this.labTitleId = report.titleId;
      this.labSeedsOut = joinPath(resolvedProj, 'seeds');
      try {
        const info = await this.#api.openProject(resolvedProj);
        if (seq === this.#initSeq) {
          this.#applyProjectContext(info);
          void this.loadProfile();
        }
      } catch {
        // Fallback context fields are already populated above.
      }
      toasts.show(`Initialized Kit Studio project for ${report.titleId}`, 'ok');
      return report;
    } catch (e) {
      if (seq !== this.#initSeq) return null;
      this.initReport = null;
      this.initError = studioError(e);
      this.#noteProblem(e, 'init');
      return null;
    } finally {
      if (seq === this.#initSeq) this.initBusy = false;
    }
  }

  sendArtifactToLab(path: string): void {
    const clean = path.trim();
    if (clean) this.labArtifactPath = clean;
    this.subView = 'lab';
  }

  sendArtifactToVerify(path: string): void {
    const clean = path.trim();
    if (clean) this.verifyPath = clean;
    this.subView = 'verify';
    if (this.verifyPath.trim()) {
      void this.verify();
    }
  }

  async loadProfile(): Promise<void> {
    const projectDir = (this.activeProject?.projectDir ?? this.projectDir).trim();
    if (!projectDir) return;
    const dumpDir = optText(this.dumpLink?.path ?? this.initDumpDir);
    const pSeq = ++this.#profileSeq;
    const tSeq = ++this.#patchesSeq;
    this.runtimeBusy = true;
    this.patchesBusy = true;
    this.runtimeError = null;
    this.patchesError = null;
    try {
      const [rt, pat] = await Promise.all([
        this.#api.runtimeLoad(projectDir),
        this.#api.patchesCheck(projectDir, dumpDir),
      ]);
      if (pSeq === this.#profileSeq) {
        this.runtimeDoc = rt;
        this.clearProblem('profile');
      }
      if (tSeq === this.#patchesSeq) {
        this.patchesReport = pat;
        this.patchesToml = pat.rawToml || 'format = "patch-ops/1"\n';
      }
    } catch (e) {
      if (pSeq === this.#profileSeq) this.runtimeError = studioError(e);
      if (tSeq === this.#patchesSeq) this.patchesError = studioError(e);
      this.#noteProblem(e, 'profile');
    } finally {
      if (pSeq === this.#profileSeq) this.runtimeBusy = false;
      if (tSeq === this.#patchesSeq) this.patchesBusy = false;
    }
  }

  async saveRuntime(config?: RuntimeConfigDoc): Promise<RuntimeSaveReport | null> {
    const projectDir = (this.activeProject?.projectDir ?? this.projectDir).trim();
    const doc = config ?? this.runtimeDoc;
    if (!projectDir) {
      this.runtimeError = 'Open or create a kit project first.';
      return null;
    }
    if (!doc) {
      this.runtimeError = 'Load a runtime profile before saving.';
      return null;
    }
    const seq = ++this.#profileSeq;
    this.runtimeBusy = true;
    this.runtimeError = null;
    try {
      const report = await this.#api.runtimeSave(projectDir, doc);
      if (seq !== this.#profileSeq) return null;
      this.runtimeSaved = report;
      this.runtimeDoc = { ...doc, present: true };
      this.profileCompileReport = null;
      this.profileCompileError = null;
      this.clearProblem('profile');
      toasts.show(
        report.manifestUpdated ? 'Saved runtime profile and kit baseline' : 'Saved runtime profile',
        'ok',
      );
      return report;
    } catch (e) {
      if (seq !== this.#profileSeq) return null;
      this.runtimeError = studioError(e);
      this.#noteProblem(e, 'profile');
      return null;
    } finally {
      if (seq === this.#profileSeq) this.runtimeBusy = false;
    }
  }

  async compileProfilePreview(): Promise<CompileProfileReport | null> {
    const projectDir = (this.activeProject?.projectDir ?? this.projectDir).trim();
    if (!projectDir) {
      this.profileCompileError = 'Open or create a kit project first.';
      return null;
    }
    const seq = ++this.#compileSeq;
    this.profileCompiling = true;
    this.profileCompileError = null;
    try {
      const report = await this.#api.compileProfile(projectDir, null);
      if (seq !== this.#compileSeq) return null;
      this.profileCompileReport = report;
      this.clearProblem('profile');
      toasts.show(
        report.ok
          ? `Compiled profile.bin preview (${report.byteLen} bytes)`
          : 'profile.bin compilation reported issues',
        report.ok ? 'ok' : 'warn',
      );
      return report;
    } catch (e) {
      if (seq !== this.#compileSeq) return null;
      this.profileCompileReport = null;
      this.profileCompileError = studioError(e);
      this.#noteProblem(e, 'profile');
      return null;
    } finally {
      if (seq === this.#compileSeq) this.profileCompiling = false;
    }
  }

  async checkPatches(): Promise<PatchesCheckReport | null> {
    const projectDir = (this.activeProject?.projectDir ?? this.projectDir).trim();
    if (!projectDir) {
      this.patchesError = 'Open or create a kit project first.';
      return null;
    }
    const dumpDir = optText(this.dumpLink?.path ?? this.initDumpDir);
    const seq = ++this.#patchesSeq;
    this.patchesBusy = true;
    this.patchesError = null;
    try {
      const report = await this.#api.patchesCheck(projectDir, dumpDir);
      if (seq !== this.#patchesSeq) return null;
      this.patchesReport = report;
      if (report.valid) {
        this.clearProblem('profile');
        toasts.show(
          report.dumpChecked
            ? `Patches valid (${report.matchedCount} matched against dump)`
            : 'Patches syntax valid',
          'ok',
        );
      } else {
        toasts.show(
          report.parseError ? 'Patches parse failed' : `${report.failedCount} patch check(s) failed`,
          'warn',
        );
      }
      return report;
    } catch (e) {
      if (seq !== this.#patchesSeq) return null;
      this.patchesError = studioError(e);
      this.#noteProblem(e, 'profile');
      return null;
    } finally {
      if (seq === this.#patchesSeq) this.patchesBusy = false;
    }
  }

  get setupComplete(): boolean {
    if (this.toolchainStatus?.ready) return true;
    return Boolean(this.recompDoctorReport?.readyForIngest && this.recompDoctorReport?.readyForPack);
  }

  get effectiveWorkDir(): string {
    const manual = this.recompWorkDir.trim();
    if (manual) return manual;
    const root = this.recompEnv.workRoot?.trim() ?? '';
    if (!root) return '';
    const sub = this.recompBaseTitleId.trim() || this.activeProject?.titleId || 'workspace';
    return joinPath(root, sub);
  }

  async loadRecompEngines(): Promise<EngineDescriptor[]> {
    try {
      const list = await this.#api.recompEngines();
      this.recompEngines = list;
      const active = list.find((e) => e.active)?.id ?? this.recompEnv.activeEngine ?? 'peanuts';
      status.activeEngine = active;
      return list;
    } catch {
      return this.recompEngines;
    }
  }

  async loadRecompEnv(): Promise<void> {
    try {
      const cfg = await this.#api.recompEnvGet();
      this.recompEnv = cfg;
      status.activeEngine = cfg.activeEngine?.trim() || 'peanuts';
      await this.loadRecompEngines();
      await this.runRecompDoctor();
      await this.refreshRecompGuide();
    } catch (e) {
      this.recompError = studioError(e);
    }
  }

  async saveRecompEnv(cfg?: RecompEnvConfig): Promise<RecompEnvConfig | null> {
    this.recompBusy = true;
    this.recompError = null;
    try {
      const saved = await this.#api.recompEnvSet(cfg ?? this.recompEnv);
      this.recompEnv = saved;
      status.activeEngine = saved.activeEngine?.trim() || 'peanuts';
      this.clearProblem('recomp');
      await this.loadRecompEngines();
      await this.runRecompDoctor();
      await this.refreshRecompGuide();
      toasts.show('Saved local engine and key settings', 'ok');
      return saved;
    } catch (e) {
      this.recompError = studioError(e);
      this.#noteProblem(e, 'recomp');
      return null;
    } finally {
      this.recompBusy = false;
    }
  }

  async connectEngine(opts: ConnectEngineOptions): Promise<ConnectEngineReport | null> {
    this.recompConnecting = true;
    this.recompError = null;
    try {
      const rep = await this.#api.recompConnectEngine(opts);
      this.recompConnectReport = rep;
      const cfg = await this.#api.recompEnvGet();
      this.recompEnv = cfg;
      status.activeEngine = cfg.activeEngine?.trim() || 'peanuts';
      await this.loadRecompEngines();
      await this.runRecompDoctor();
      await this.refreshRecompGuide();
      toasts.show(
        rep.dryRun
          ? `Engine setup planned (${rep.action})`
          : rep.action === 'updated_repo'
            ? `Updated ${rep.engineId}`
            : `Connected ${rep.engineId}`,
        'ok',
      );
      return rep;
    } catch (e) {
      this.recompError = studioError(e);
      this.#noteProblem(e, 'recomp');
      return null;
    } finally {
      this.recompConnecting = false;
    }
  }

  async setActiveEngine(engineId: string): Promise<void> {
    const clean = engineId.trim();
    if (!clean) return;
    await this.saveRecompEnv({ ...this.recompEnv, activeEngine: clean });
  }

  async loadToolchainStatus(): Promise<ToolchainStatus | null> {
    try {
      const st = await this.#api.toolchainStatus();
      this.toolchainStatus = st;
      return st;
    } catch {
      return this.toolchainStatus;
    }
  }

  async installToolchain(engineId?: string): Promise<void> {
    if (this.toolchainInstalling) return;
    this.toolchainInstalling = true;
    this.toolchainError = null;
    this.toolchainLog = [];
    this.toolchainProgress = {
      stage: 'starting',
      step: 1,
      totalSteps: 5,
      message: 'Starting isolated toolchain setup',
      doneBytes: 0,
      totalBytes: null,
      logLine: null,
    };

    let unlisten: (() => void) | null = null;
    try {
      if (inTauri) {
        const { listen } = await import('@tauri-apps/api/event');
        unlisten = await listen<ToolchainProgress>('toolchain-progress', (ev) => {
          this.toolchainProgress = ev.payload;
          if (ev.payload.logLine) {
            this.toolchainLog = [...this.toolchainLog.slice(-39), ev.payload.logLine];
          }
        });
      }
      const res = await this.#api.toolchainInstall(engineId ?? this.recompEnv.activeEngine ?? 'peanuts');
      this.toolchainStatus = res.status;
      this.clearProblem('recomp');
      await this.loadRecompEnv();
      toasts.show(res.ok ? 'Build tools and target engine are ready' : 'Setup finished with warnings', res.ok ? 'ok' : 'warn');
    } catch (e) {
      const msg = studioError(e);
      this.toolchainError = msg;
      this.recompError = msg;
      this.#noteProblem(e, 'recomp');
    } finally {
      unlisten?.();
      this.toolchainInstalling = false;
    }
  }

  async cancelToolchainInstall(): Promise<void> {
    try {
      await this.#api.toolchainCancel();
      toasts.show('Cancelling build tools setup', 'info');
    } catch {
      // ignore if already stopped
    }
  }

  async pickAndSaveProdKeys(path: string): Promise<void> {
    const clean = path.trim();
    if (!clean) return;
    await this.saveRecompEnv({ ...this.recompEnv, prodKeys: clean });
    await this.loadToolchainStatus();
  }

  async runRecompDoctor(): Promise<RecompDoctorReport | null> {
    try {
      const rep = await this.#api.recompDoctor();
      this.recompDoctorReport = rep;
      return rep;
    } catch (e) {
      this.recompError = studioError(e);
      return null;
    }
  }

  async buildRecompImporter(
    dryRun = this.rehearseMode,
    buildDir: string | null = null,
  ): Promise<RecompBuildImporterReport | null> {
    const seq = ++this.#recompSeq;
    this.recompBusy = true;
    this.recompError = null;
    try {
      const rep = await this.#api.recompBuildImporter({ buildDir, dryRun });
      if (seq !== this.#recompSeq) return null;
      this.recompBuildImporterReport = rep;
      this.clearProblem('recomp');
      if (!rep.dryRun && rep.ok) {
        await this.runRecompDoctor();
        await this.refreshRecompGuide();
      }
      toasts.show(rep.dryRun ? 'Importer build planned (rehearse)' : 'Built nximport_cli binary', 'ok');
      return rep;
    } catch (e) {
      if (seq !== this.#recompSeq) return null;
      this.recompError = studioError(e);
      this.#noteProblem(e, 'recomp');
      return null;
    } finally {
      if (seq === this.#recompSeq) this.recompBusy = false;
    }
  }

  async refreshRecompGuide(): Promise<RecompGuideReport | null> {
    try {
      const rep = await this.#api.recompNext(
        optText(this.activeProject?.projectDir ?? this.projectDir),
        optText(this.effectiveWorkDir),
      );
      this.recompGuide = rep;
      return rep;
    } catch {
      return null;
    }
  }

  addRecompInputs(paths: string[]): void {
    const next = [...this.recompInputs];
    let added = false;
    for (const raw of paths) {
      const p = raw.trim();
      if (p && !next.includes(p)) {
        next.push(p);
        added = true;
      }
    }
    this.recompInputs = next;
    if (added && this.recompDoctorReport?.readyForIngest && this.recompDoctorReport?.readyForPack) {
      void this.probeSwitchFiles();
    }
  }

  removeRecompInput(path: string): void {
    this.recompInputs = this.recompInputs.filter((p) => p !== path);
  }

  async probeSwitchFiles(): Promise<RecompProbeReport | null> {
    if (this.recompInputs.length === 0) {
      this.recompError = 'Add at least one .nsp or .xci file first.';
      return null;
    }
    const seq = ++this.#recompSeq;
    this.recompBusy = true;
    this.recompError = null;
    try {
      const rep = await this.#api.recompProbe(this.recompInputs);
      if (seq !== this.#recompSeq) return null;
      this.recompProbeReport = rep;
      if (rep.groups.length > 0 && !this.recompBaseTitleId.trim()) {
        this.recompBaseTitleId = rep.groups[0].appId;
      }
      this.clearProblem('recomp');
      return rep;
    } catch (e) {
      if (seq !== this.#recompSeq) return null;
      this.recompProbeReport = null;
      this.recompError = studioError(e);
      this.#noteProblem(e, 'recomp');
      return null;
    } finally {
      if (seq === this.#recompSeq) this.recompBusy = false;
    }
  }

  async runRecompIngest(dryRun = this.rehearseMode): Promise<RecompIngestReport | null> {
    if (this.recompInputs.length === 0) {
      this.recompError = 'Add at least one .nsp, .xci, or .nup file first.';
      return null;
    }
    const outDir = this.effectiveWorkDir;
    if (!outDir) {
      this.recompError = 'Set a default work folder in Settings -> Engines and keys (or override work dir).';
      return null;
    }
    const seq = ++this.#recompSeq;
    this.recompBusy = true;
    this.recompError = null;
    try {
      const rep = await this.#api.recompIngest({
        inputs: this.recompInputs,
        outDir,
        baseTitleId: optText(this.recompBaseTitleId),
        extractFirmwareFonts: this.recompExtractFonts,
        dryRun,
      });
      if (seq !== this.#recompSeq) return null;
      this.recompIngestReport = rep;
      this.recompWorkDir = outDir;
      if (!rep.dryRun && rep.extractedModules.length > 0) {
        this.initDumpDir = outDir;
        if (rep.baseTitleId) this.labTitleId = rep.baseTitleId;
      }
      this.clearProblem('recomp');
      await this.refreshRecompGuide();
      toasts.show(rep.dryRun ? 'Ingest planned (rehearse)' : 'Ingested container and ExeFS', 'ok');
      return rep;
    } catch (e) {
      if (seq !== this.#recompSeq) return null;
      this.recompError = studioError(e);
      this.#noteProblem(e, 'recomp');
      return null;
    } finally {
      if (seq === this.#recompSeq) this.recompBusy = false;
    }
  }

  async runRecompSurvey(dryRun = this.rehearseMode): Promise<RecompSurveyReport | null> {
    const workDir = this.effectiveWorkDir;
    if (!workDir) {
      this.recompError = 'Set a work folder with extracted exefs/ first.';
      return null;
    }
    const seq = ++this.#recompSeq;
    this.recompBusy = true;
    this.recompError = null;
    try {
      const rep = await this.#api.recompSurvey({
        workOrExefsDir: workDir,
        referenceExefsDir: null,
        dryRun,
      });
      if (seq !== this.#recompSeq) return null;
      this.recompSurveyReport = rep;
      this.clearProblem('recomp');
      await this.refreshRecompGuide();
      toasts.show(rep.dryRun ? 'Survey planned (rehearse)' : 'Survey finished', 'ok');
      return rep;
    } catch (e) {
      if (seq !== this.#recompSeq) return null;
      this.recompError = studioError(e);
      this.#noteProblem(e, 'recomp');
      return null;
    } finally {
      if (seq === this.#recompSeq) this.recompBusy = false;
    }
  }

  async runRecompPack(dryRun = this.rehearseMode): Promise<RecompPackReport | null> {
    const workNup = this.recompIngestReport?.nupPath;
    const inputs = this.recompInputs.length > 0 ? this.recompInputs : workNup ? [workNup] : [];
    if (inputs.length === 0) {
      this.recompError = 'Add game inputs or run ingest first.';
      return null;
    }
    const seq = ++this.#recompSeq;
    this.recompBusy = true;
    this.recompError = null;
    try {
      const rep = await this.#api.recompPack({
        inputs,
        nupOut: workNup || null,
        updateVersion: null,
        anyVersion: this.recompAnyVersion,
        codeOnly: this.recompCodeOnly,
        dryRun,
      });
      if (seq !== this.#recompSeq) return null;
      this.recompPackReport = rep;
      this.clearProblem('recomp');
      await this.refreshRecompGuide();
      toasts.show(rep.dryRun ? 'Pack planned (rehearse)' : rep.ok ? 'Pack build finished' : 'Pack build failed', rep.ok ? 'ok' : 'bad');
      return rep;
    } catch (e) {
      if (seq !== this.#recompSeq) return null;
      this.recompError = studioError(e);
      this.#noteProblem(e, 'recomp');
      return null;
    } finally {
      if (seq === this.#recompSeq) this.recompBusy = false;
    }
  }

  async runRecompPortUpdate(dryRun = this.rehearseMode): Promise<RecompPortUpdateReport | null> {
    const oldExefsDir = this.recompOldExefsDir.trim();
    const newExefsDir = this.recompNewExefsDir.trim();
    const projectDir = (this.activeProject?.projectDir ?? this.projectDir).trim();
    if (!oldExefsDir || !newExefsDir) {
      this.recompError = 'Choose both the old ExeFS folder and the new ExeFS folder.';
      return null;
    }
    if (!projectDir) {
      this.recompError = 'Open or create a kit project before porting an update.';
      return null;
    }
    const seq = ++this.#recompSeq;
    this.recompBusy = true;
    this.recompError = null;
    try {
      const rep = await this.#api.recompPortUpdate({
        oldExefsDir,
        newExefsDir,
        projectDir,
        versionLabel: optText(this.recompPortVersion),
        dryRun,
      });
      if (seq !== this.#recompSeq) return null;
      this.recompPortReport = rep;
      this.clearProblem('recomp');
      toasts.show(rep.dryRun ? 'Update port planned (rehearse)' : 'Update port analysis finished', 'ok');
      return rep;
    } catch (e) {
      if (seq !== this.#recompSeq) return null;
      this.recompPortReport = null;
      this.recompError = studioError(e);
      this.#noteProblem(e, 'recomp');
      return null;
    } finally {
      if (seq === this.#recompSeq) this.recompBusy = false;
    }
  }

  async runRecompDiagnose(): Promise<RecompDiagnoseReport | null> {
    const logPath = this.recompLogPath.trim();
    if (!logPath) {
      this.recompError = 'Choose a game run log, log folder, or bug-report .zip first.';
      return null;
    }
    const seq = ++this.#recompSeq;
    this.recompBusy = true;
    this.recompError = null;
    try {
      const rep = await this.#api.recompDiagnose({
        logPath,
        logcatPath: optText(this.recompLogcatPath),
        exitInfoPath: null,
        tailLines: 20,
      });
      if (seq !== this.#recompSeq) return null;
      this.recompDiagnoseReport = rep;
      this.clearProblem('recomp');
      await this.refreshRecompGuide();
      return rep;
    } catch (e) {
      if (seq !== this.#recompSeq) return null;
      this.recompError = studioError(e);
      this.#noteProblem(e, 'recomp');
      return null;
    } finally {
      if (seq === this.#recompSeq) this.recompBusy = false;
    }
  }

  async savePatches(tomlText?: string): Promise<PatchesCheckReport | null> {
    const projectDir = (this.activeProject?.projectDir ?? this.projectDir).trim();
    if (!projectDir) {
      this.patchesError = 'Open or create a kit project first.';
      return null;
    }
    const dumpDir = optText(this.dumpLink?.path ?? this.initDumpDir);
    const seq = ++this.#patchesSeq;
    this.patchesBusy = true;
    this.patchesError = null;
    try {
      const report = await this.#api.patchesSave(projectDir, tomlText ?? this.patchesToml, dumpDir);
      if (seq !== this.#patchesSeq) return null;
      this.patchesReport = report;
      this.patchesToml = report.rawToml;
      this.clearProblem('profile');
      toasts.show(
        report.valid
          ? `Saved patches.toml (${report.typedOpCount} ops, ${report.rawCutCount} cuts)`
          : `Saved patches.toml (${report.failedCount} expect check warning(s))`,
        report.valid ? 'ok' : 'warn',
      );
      return report;
    } catch (e) {
      if (seq !== this.#patchesSeq) return null;
      this.patchesError = studioError(e);
      this.#noteProblem(e, 'profile');
      return null;
    } finally {
      if (seq === this.#patchesSeq) this.patchesBusy = false;
    }
  }

  async refreshAdbStatus(adbOverride: string | null = null): Promise<StudioAdbStatus | null> {
    try {
      const status = await this.#api.adbStatus(adbOverride);
      this.labAdb = status;
      return status;
    } catch (e) {
      this.labError = studioError(e);
      this.#noteProblem(e, 'lab');
      return null;
    }
  }

  async discoverLab(adbOverride: string | null = null): Promise<void> {
    const seq = ++this.#labSeq;
    this.labDiscovering = true;
    this.labError = null;
    try {
      const report = await this.#api.labDiscover(adbOverride);
      if (seq !== this.#labSeq) return;
      this.labAdb = report.adb;
      this.labTargets = report.targets;
      this.labDiagnostics = report.diagnostics;
      const hasSelected = report.targets.some((t) => t.id === this.labSelectedTargetId);
      if (!hasSelected) {
        const preferred = report.targets.find((t) => t.usable) ?? report.targets[0];
        this.labSelectedTargetId = preferred?.id ?? '';
      }
      if (this.labSelectedTargetId) {
        await this.validateLabTarget(adbOverride);
      } else {
        this.labValidation = null;
        this.labValidationError = null;
      }
    } catch (e) {
      if (seq !== this.#labSeq) return;
      this.labError = studioError(e);
      this.#noteProblem(e, 'lab');
    } finally {
      if (seq === this.#labSeq) this.labDiscovering = false;
    }
  }

  async selectLabTarget(targetId: string, adbOverride: string | null = null): Promise<void> {
    this.labSelectedTargetId = targetId.trim();
    this.labPushReport = null;
    this.labPushError = null;
    this.labSmokeReport = null;
    this.labSmokeError = null;
    this.labPullReport = null;
    this.labPullError = null;
    if (this.labSelectedTargetId) {
      await this.validateLabTarget(adbOverride);
    } else {
      this.labValidation = null;
      this.labValidationError = null;
    }
  }

  async validateLabTarget(adbOverride: string | null = null): Promise<TargetValidation | null> {
    const targetId = this.labSelectedTargetId.trim();
    if (!targetId) {
      this.labValidation = null;
      this.labValidationError = 'Select a discovered test target first.';
      return null;
    }
    const seq = ++this.#validateSeq;
    this.labValidating = true;
    this.labValidationError = null;
    try {
      const res = await this.#api.labValidateTarget(adbOverride, targetId);
      if (seq !== this.#validateSeq) return null;
      this.labValidation = res;
      return res;
    } catch (e) {
      if (seq !== this.#validateSeq) return null;
      this.labValidation = null;
      this.labValidationError = studioError(e);
      this.#noteProblem(e, 'lab');
      return null;
    } finally {
      if (seq === this.#validateSeq) this.labValidating = false;
    }
  }

  async pushLabArtifact(adbOverride: string | null = null): Promise<LabPushReport | null> {
    const targetId = this.labSelectedTargetId.trim();
    const artifact = this.labArtifactPath.trim();
    if (!targetId) {
      this.labPushError = 'Select a verified test target first.';
      return null;
    }
    if (!artifact) {
      this.labPushError = 'Choose a .pnk, .mnmf, or .mncf artifact to push.';
      return null;
    }
    const seq = ++this.#pushSeq;
    this.labPushing = true;
    this.labPushError = null;
    try {
      const report = await this.#api.labPush(adbOverride, targetId, artifact, this.rehearseMode);
      if (seq !== this.#pushSeq) return null;
      this.labPushReport = report;
      toasts.show(report.dryRun ? 'Push plan verified (dry run)' : 'Artifact staged to test target', 'ok');
      return report;
    } catch (e) {
      if (seq !== this.#pushSeq) return null;
      this.labPushReport = null;
      this.labPushError = studioError(e);
      this.#noteProblem(e, 'lab');
      return null;
    } finally {
      if (seq === this.#pushSeq) this.labPushing = false;
    }
  }

  toggleSmokeAspect(aspect: string): void {
    const clean = aspect.trim();
    if (!clean) return;
    if (this.labSmokeAspects.includes(clean)) {
      this.labSmokeAspects = this.labSmokeAspects.filter((a) => a !== clean);
    } else {
      this.labSmokeAspects = [...this.labSmokeAspects, clean];
    }
  }

  async runLabSmoke(adbOverride: string | null = null): Promise<SmokeReport | null> {
    const targetId = this.labSelectedTargetId.trim();
    const titleId = this.labTitleId.trim();
    if (!targetId) {
      this.labSmokeError = 'Select a verified test target first.';
      return null;
    }
    if (!titleId) {
      this.labSmokeError = 'Enter a 16-hex Title ID (for example 0100000000ABC000).';
      return null;
    }
    if (this.labSmokeAspects.length === 0) {
      this.labSmokeError = 'Select at least one aspect ratio to smoke test.';
      return null;
    }
    const seq = ++this.#smokeSeq;
    this.labSmoking = true;
    this.labSmokeError = null;
    try {
      const report = await this.#api.labSmoke(
        adbOverride,
        targetId,
        titleId,
        [...this.labSmokeAspects],
        parseSmokeSeconds(this.labSmokeSeconds),
        optText(this.labSmokeOutDir),
        this.rehearseMode,
      );
      if (seq !== this.#smokeSeq) return null;
      this.labSmokeReport = report;
      this.clearProblem('lab');
      if (!report.dryRun) {
        this.labRuns = [...this.labRuns, report];
        this.labRunIndex = this.labRuns.length - 1;
        this.labPassIndex = Math.min(this.labPassIndex, Math.max(0, report.runs.length - 1));
        for (const r of report.runs) void this.loadImage(r.screenshotPath);
      }
      toasts.show(report.dryRun ? 'Smoke run planned (dry run)' : 'Save-isolated smoke run finished', 'ok');
      return report;
    } catch (e) {
      if (seq !== this.#smokeSeq) return null;
      this.labSmokeReport = null;
      this.labSmokeError = studioError(e);
      this.#noteProblem(e, 'lab');
      return null;
    } finally {
      if (seq === this.#smokeSeq) this.labSmoking = false;
    }
  }

  async pullLabSeeds(adbOverride: string | null = null): Promise<LabPullReport | null> {
    const targetId = this.labSelectedTargetId.trim();
    const titleId = this.labTitleId.trim();
    const outDir = this.labSeedsOut.trim();
    if (!targetId) {
      this.labPullError = 'Select a verified test target first.';
      return null;
    }
    if (!titleId) {
      this.labPullError = 'Enter a 16-hex Title ID.';
      return null;
    }
    if (!outDir) {
      this.labPullError = 'Choose an output directory for pulled seeds.';
      return null;
    }
    const seq = ++this.#pullSeq;
    this.labPulling = true;
    this.labPullError = null;
    try {
      const report = await this.#api.labPullSeeds(
        adbOverride,
        targetId,
        titleId,
        outDir,
        this.rehearseMode,
      );
      if (seq !== this.#pullSeq) return null;
      this.labPullReport = report;
      toasts.show(
        report.dryRun ? 'Seed pull planned (dry run)' : `Pulled ${report.pulledCount} seed file(s)`,
        'ok',
      );
      return report;
    } catch (e) {
      if (seq !== this.#pullSeq) return null;
      this.labPullReport = null;
      this.labPullError = studioError(e);
      this.#noteProblem(e, 'lab');
      return null;
    } finally {
      if (seq === this.#pullSeq) this.labPulling = false;
    }
  }
  #noteProblem(e: unknown, step: StudioSubView): void {
    const p = studioProblem(e, step);
    this.problems = { ...this.problems, [p.step ?? step]: p };
    this.#badge();
  }

  #badge(): void {
    status.badges.studio = Object.keys(this.problems).length || undefined;
  }

  /** Display plans per shape for the Lab's safe-area view, from the same rules as Screen Fill. */
  labPlans = $state<Record<string, DisplayPlanReport>>({});

  async planForAspect(aspect: string): Promise<DisplayPlanReport | null> {
    const screen = this.screenTomlPath.trim();
    if (!screen) return null;
    const hit = this.labPlans[aspect];
    if (hit) return hit;
    try {
      const plan = await this.#api.displayPlan(
        screen,
        aspect,
        this.displayMode,
        normalizeInsetsInput(this.insetsText),
        optText(this.panesJsonPath),
        optText(this.displayBlytPath),
      );
      this.labPlans = { ...this.labPlans, [aspect]: plan };
      return plan;
    } catch {
      return null;
    }
  }

  /** Forgets the problem of a step (after its action succeeded or the person dismissed it). */
  clearProblem(step: StudioSubView): void {
    if (!this.problems[step]) return;
    const next = { ...this.problems };
    delete next[step];
    this.problems = next;
    this.#badge();
  }

  /** How many steps show a problem now (the sidebar badge). */
  get problemCount(): number {
    return Object.keys(this.problems).length;
  }

  /** The project's dump link on this computer, if a project is open. */
  get dumpLink(): DumpLink | null {
    return this.activeProject?.dump ?? null;
  }

  #applyDumpLink(): void {
    const link = this.activeProject?.dump;
    if (!link) return;
    if (link.path && (link.state === 'linked' || link.state === 'other_build')) {
      this.initDumpDir = link.path;
      this.verifyDump = link.path;
    }
    if (link.problem) {
      this.problems = { ...this.problems, init: { ...link.problem, step: 'init' } };
      this.#badge();
    } else {
      this.clearProblem('init');
    }
  }

  /** Links a dump folder to the open project, on this computer only. */
  async linkDump(dumpDir: string): Promise<boolean> {
    const project = this.activeProject?.projectDir ?? this.projectDir.trim();
    if (!project || !dumpDir.trim()) return false;
    this.dumpBusy2 = true;
    try {
      const info = await this.#api.dumpLinkSet(project, dumpDir.trim());
      this.activeProject = info;
      this.#applyDumpLink();
      toasts.show('Dump linked on this computer', 'ok');
      return true;
    } catch (e) {
      this.#noteProblem(e, 'init');
      return false;
    } finally {
      this.dumpBusy2 = false;
    }
  }

  /** Forgets the open project's dump on this computer. */
  async unlinkDump(): Promise<void> {
    const project = this.activeProject?.projectDir;
    if (!project) return;
    try {
      this.activeProject = await this.#api.dumpLinkClear(project);
      this.clearProblem('init');
    } catch (e) {
      this.#noteProblem(e, 'init');
    }
  }

  /** Sets the safe insets from the sliders and keeps the planner's text form in step. */
  setInsets(next: SafeInsets): void {
    this.insets = next;
    this.insetsText = insetsToText(next);
  }

  /** Switches between Rehearse and Live. Going live asks once per session. */
  setLive(live: boolean): void {
    if (!live) {
      this.rehearseMode = true;
      return;
    }
    if (this.liveConfirmed) {
      this.rehearseMode = false;
      return;
    }
    this.pendingConfirm = 'live';
  }

  /** Answers the open confirmation. */
  async answerConfirm(yes: boolean): Promise<void> {
    const which = this.pendingConfirm;
    this.pendingConfirm = null;
    if (!yes || !which) return;
    if (which === 'live') {
      this.liveConfirmed = true;
      this.rehearseMode = false;
    } else {
      this.signConfirmed = true;
      await this.exportKit(false);
    }
  }

  /**
   * Checks (dry run) or exports the kit, signed when a key is chosen. The first signed export of a session asks
   * first; a check never opens the key.
   */
  async exportKit(dryRun: boolean): Promise<UniversalExportReport | null> {
    const signing = this.exportKeyId.trim() !== '';
    if (signing && !dryRun && !this.signConfirmed) {
      this.pendingConfirm = 'sign';
      return null;
    }
    this.clearProblem('export');
    const report = signing ? await this.exportSignedProject(dryRun) : await this.exportProject(dryRun);
    if (report) this.clearProblem('export');
    return report;
  }

  /** The smoke run shown now. */
  get currentRun(): SmokeReport | null {
    return this.labRuns[this.labRunIndex] ?? null;
  }

  /** Loads a screenshot for the viewer once; failures leave the pass without a picture. */
  async loadImage(path: string | null | undefined): Promise<void> {
    if (!path || this.labImages[path]) return;
    try {
      const url = await this.#api.readImage(path);
      this.labImages = { ...this.labImages, [path]: url };
    } catch {
      // A missing picture is shown as "No screenshot" in place.
    }
  }

  /** Saves the recipe draft into the open project's content/ folder, named after its patch id. */
  async saveRecipeToProject(): Promise<RecipeSaveReport | null> {
    const project = this.activeProject?.projectDir ?? this.projectDir.trim();
    if (!project) {
      this.saveError = 'Open or create a kit project first.';
      return null;
    }
    const name = (this.draftId.trim() || 'content-patch').replace(/[^A-Za-z0-9_-]+/g, '_');
    const report = await this.saveContentRecipe(joinPath(project, 'content', `${name}.toml`));
    if (report) this.clearProblem('content');
    return report;
  }

  /** Appends the confirmed device report to the project's compat.toml. */
  async addCompatReport(draft: DeviceReportDraft): Promise<boolean> {
    const project = this.activeProject?.projectDir ?? this.projectDir.trim();
    if (!project) return false;
    this.compatBusy = true;
    try {
      await this.#api.compatAddReport(project, draft);
      this.compatAdded = `${draft.device}, ${draft.screenShape ?? ''}`.trim();
      this.compatDraft = null;
      this.clearProblem('lab');
      toasts.show('Device report added to compat.toml', 'ok');
      return true;
    } catch (e) {
      this.#noteProblem(e, 'lab');
      return false;
    } finally {
      this.compatBusy = false;
    }
  }
}

export const studio = new StudioStore();
