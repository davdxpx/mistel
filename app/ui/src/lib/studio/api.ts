import type {
  ContentApplyReport,
  ContentListReport,
  ContentMergeReport,
  DisplayPlanReport,
  DumpReport,
  KitDiffReport,
  LabPullReport,
  LabPushReport,
  OperationMode,
  ProjectInitReport,
  RecipeDraft,
  RecipeSaveReport,
  SafeInsets,
  SmokeReport,
  StudioAdbStatus,
  StudioBackend,
  StudioLabDiscoveryReport,
  StudioProjectInfo,
  TargetInfo,
  TargetValidation,
  UniversalExportReport,
  UniversalVerifyReport,
} from './types';

async function invoke<T>(cmd: string, args: Record<string, unknown> = {}): Promise<T> {
  const { invoke } = await import('@tauri-apps/api/core');
  return invoke<T>(cmd, args);
}

export function studioError(e: unknown): string {
  if (e && typeof e === 'object' && 'message' in e && typeof (e as { message: unknown }).message === 'string') {
    return (e as { message: string }).message;
  }
  return String(e);
}

/** Tauri-backed Studio commands (app/src-tauri/src/studio.rs). */
export const tauriStudio: StudioBackend = {
  targets: () => invoke<TargetInfo[]>('studio_targets'),
  verify: (path, dump, trust) => invoke<UniversalVerifyReport>('studio_verify', { path, dump, trust }),
  exportProject: (target, projectDir, outputPath, dryRun) =>
    invoke<UniversalExportReport>('studio_export', { target, projectDir, outputPath, dryRun }),
  exportSignedProject: (target, projectDir, outputPath, keyId, dryRun) =>
    invoke<UniversalExportReport>('studio_export_signed', {
      target,
      projectDir,
      outputPath,
      keyId,
      dryRun,
    }),
  openProject: (projectDir) => invoke<StudioProjectInfo>('studio_project_open', { projectDir }),
  diff: (oldPath, newPath) => invoke<KitDiffReport>('studio_diff', { oldPath, newPath }),
  contentList: (path, inner) => invoke<ContentListReport>('studio_content_list', { path, inner }),
  contentPreview: (target, recipes, features, locale) =>
    invoke<ContentMergeReport>('studio_content_preview', { target, recipes, features, locale }),
  contentApply: (input, output, recipes, features, locale) =>
    invoke<ContentApplyReport>('studio_content_apply', { input, output, recipes, features, locale }),
  contentSaveRecipe: (outputPath, draft: RecipeDraft, sourceFile) =>
    invoke<RecipeSaveReport>('studio_content_save_recipe', { outputPath, draft, sourceFile }),
  displayPlan: (
    screenTomlPath,
    aspect,
    mode: OperationMode,
    insets: string | SafeInsets | null,
    panesJsonPath,
    blytPath = null,
  ) =>
    invoke<DisplayPlanReport>('studio_display_plan', {
      screenTomlPath,
      aspect,
      mode,
      insets,
      panesJsonPath,
      blytPath,
    }),
  dumpInspect: (dumpDir) => invoke<DumpReport>('studio_dump_inspect', { dumpDir }),
  initProject: (dumpDir, projectDir, name, targets, version, force) =>
    invoke<ProjectInitReport>('studio_init_project', {
      dumpDir,
      projectDir,
      name,
      targets,
      version,
      force,
    }),
  adbStatus: (adb) => invoke<StudioAdbStatus>('studio_adb_status', { adb }),
  labDiscover: (adb) => invoke<StudioLabDiscoveryReport>('studio_lab_discover', { adb }),
  labValidateTarget: (adb, targetId) =>
    invoke<TargetValidation>('studio_lab_validate_target', { adb, targetId }),
  labPush: (adb, targetId, artifactPath, dryRun) =>
    invoke<LabPushReport>('studio_lab_push', { adb, targetId, artifactPath, dryRun }),
  labPullSeeds: (adb, targetId, titleId, outDir, dryRun) =>
    invoke<LabPullReport>('studio_lab_pull_seeds', { adb, targetId, titleId, outDir, dryRun }),
  labSmoke: (adb, targetId, titleId, aspects, seconds, outDir, dryRun) =>
    invoke<SmokeReport>('studio_lab_smoke', {
      adb,
      targetId,
      titleId,
      aspects,
      seconds,
      outDir,
      dryRun,
    }),
};
