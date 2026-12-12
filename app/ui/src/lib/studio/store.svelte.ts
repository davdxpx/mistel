import { toasts } from '$lib/toasts.svelte';
import { studioError, tauriStudio } from './api';
import {
  buildRecipeDraftPreview,
  exportableTargets,
  normalizeInsetsInput,
  parseFeaturesInput,
  type RecipeDraftPreview,
} from './model';
import type {
  ContentApplyReport,
  ContentListReport,
  ContentMergeReport,
  DisplayPlanReport,
  KitDiffReport,
  OperationMode,
  RecipeLayer,
  RecipeSaveReport,
  StudioBackend,
  StudioSubView,
  TargetInfo,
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

  subView = $state<StudioSubView>('verify');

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
      const canExp = exportableTargets(list);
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
}

export const studio = new StudioStore();
