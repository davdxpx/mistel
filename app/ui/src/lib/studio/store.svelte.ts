import { toasts } from '$lib/toasts.svelte';
import { studioError, tauriStudio } from './api';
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
import type {
  ContentApplyReport,
  ContentListReport,
  ContentMergeReport,
  DisplayPlanReport,
  DumpReport,
  KitDiffReport,
  LabPullReport,
  LabPushReport,
  LabTarget,
  OperationMode,
  ProjectInitReport,
  RecipeLayer,
  RecipeSaveReport,
  SmokeReport,
  StudioAdbStatus,
  StudioBackend,
  StudioProjectInfo,
  StudioSubView,
  TargetInfo,
  TargetValidation,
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
  #pullSeq = 0;

  subView = $state<StudioSubView>('init');

  // Shared Kit Studio project context across steps
  activeProject = $state<StudioProjectInfo | null>(null);
  openProjectBusy = $state(false);
  openProjectError = $state<string | null>(null);
  rehearseMode = $state(true);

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
  verifying = $state(false);
  verifyReport = $state<UniversalVerifyReport | null>(null);
  verifyError = $state<string | null>(null);

  // Export & Diff sub-view
  projectDir = $state('');
  exportTarget = $state('');
  exportKeyId = $state('');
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
  panesJsonPath = $state('');
  displayBlytPath = $state('');
  displayBusy = $state(false);
  displayReport = $state<DisplayPlanReport | null>(null);
  displayError = $state<string | null>(null);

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
      const report = await this.#api.verify(path, optText(this.verifyDump), optText(this.verifyTrust));
      if (seq !== this.#verifySeq) return null;
      this.verifyReport = report;
      return report;
    } catch (e) {
      if (seq !== this.#verifySeq) return null;
      this.verifyReport = null;
      this.verifyError = studioError(e);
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
      const report = await this.#api.exportSignedProject(target, projectDir, outputPath, keyId, dryRun);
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
      return null;
    } finally {
      if (seq === this.#exportSeq) this.exporting = false;
    }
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
      return null;
    } finally {
      if (seq === this.#dumpSeq) this.dumpBusy = false;
    }
  }

  #applyProjectContext(info: StudioProjectInfo): void {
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
      toasts.show(`Loaded kit project ${info.name} (${info.titleId})`, 'ok');
      return info;
    } catch (e) {
      if (seq !== this.#openSeq) return null;
      this.openProjectError = studioError(e);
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
        if (seq === this.#initSeq) this.#applyProjectContext(info);
      } catch {
        // Fallback context fields are already populated above.
      }
      toasts.show(`Initialized Kit Studio project for ${report.titleId}`, 'ok');
      return report;
    } catch (e) {
      if (seq !== this.#initSeq) return null;
      this.initReport = null;
      this.initError = studioError(e);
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
    this.subView = 'export';
  }

  async refreshAdbStatus(adbOverride: string | null = null): Promise<StudioAdbStatus | null> {
    try {
      const status = await this.#api.adbStatus(adbOverride);
      this.labAdb = status;
      return status;
    } catch (e) {
      this.labError = studioError(e);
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
      toasts.show(report.dryRun ? 'Smoke run planned (dry run)' : 'Save-isolated smoke run finished', 'ok');
      return report;
    } catch (e) {
      if (seq !== this.#smokeSeq) return null;
      this.labSmokeReport = null;
      this.labSmokeError = studioError(e);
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
      return null;
    } finally {
      if (seq === this.#pullSeq) this.labPulling = false;
    }
  }
}

export const studio = new StudioStore();
