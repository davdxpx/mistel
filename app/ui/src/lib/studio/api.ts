import type {
  ContentApplyReport,
  ContentListReport,
  ContentMergeReport,
  DisplayPlanReport,
  KitDiffReport,
  OperationMode,
  RecipeDraft,
  RecipeSaveReport,
  SafeInsets,
  StudioBackend,
  TargetInfo,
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
};
