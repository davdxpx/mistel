import type {
  CertificateInfo,
  CompileProfileReport,
  ContentApplyReport,
  ConnectEngineOptions,
  ConnectEngineReport,
  DeviceReportDraft,
  EngineDescriptor,
  Problem,
  StudioSubView,
  ContentListReport,
  ContentMergeReport,
  DisplayPlanReport,
  DumpReport,
  KitDiffReport,
  LabPullReport,
  LabPushReport,
  OperationMode,
  PatchesCheckReport,
  ProjectInitReport,
  RecipeDraft,
  RecipeSaveReport,
  RecompBuildImporterOptions,
  RecompBuildImporterReport,
  RecompDiagnoseReport,
  RecompDoctorReport,
  RecompEnvConfig,
  RecompGuideReport,
  RecompIngestReport,
  RecompPackReport,
  RecompPortUpdateOptions,
  RecompPortUpdateReport,
  RecompProbeReport,
  RecompSurveyReport,
  RuntimeConfigDoc,
  RuntimeSaveReport,
  SafeInsets,
  SmokeReport,
  StudioAdbStatus,
  StudioBackend,
  StudioLabDiscoveryReport,
  StudioProjectInfo,
  TargetInfo,
  TargetValidation,
  ToolchainInstallResult,
  ToolchainStatus,
  UniversalExportReport,
  UniversalVerifyReport,
} from './types';

async function invoke<T>(cmd: string, args: Record<string, unknown> = {}): Promise<T> {
  const { invoke } = await import('@tauri-apps/api/core');
  return invoke<T>(cmd, args);
}

const STEPS: StudioSubView[] = ['recomp', 'init', 'profile', 'content', 'display', 'lab', 'export', 'verify'];

/**
 * The problem for a failed Studio command. The core sends one with every error (`problem`); an error from elsewhere
 * (a plain string, a dialog failure) becomes a plain problem with its text as the detail.
 */
export function studioProblem(e: unknown, fallbackStep: StudioSubView | null = null): Problem {
  const rec = e && typeof e === 'object' ? (e as Record<string, unknown>) : null;
  const p = rec && rec.problem && typeof rec.problem === 'object' ? (rec.problem as Record<string, unknown>) : null;
  const detail = studioError(e);
  if (p && typeof p.title === 'string' && typeof p.fix === 'string') {
    const step = typeof p.step === 'string' && (STEPS as string[]).includes(p.step) ? (p.step as StudioSubView) : fallbackStep;
    const actions = Array.isArray(p.actions)
      ? p.actions
          .filter((a): a is { id: string; label: string } => !!a && typeof a.id === 'string' && typeof a.label === 'string')
          .map((a) => ({ id: a.id, label: a.label }))
      : [];
    return {
      code: typeof p.code === 'string' ? p.code : 'error',
      title: p.title,
      fix: p.fix,
      actions,
      severity: p.severity === 'warn' ? 'warn' : 'blocker',
      step,
      detail: typeof p.detail === 'string' ? p.detail : detail,
    };
  }
  return {
    code: rec && typeof rec.code === 'string' ? rec.code : 'error',
    title: 'Something went wrong',
    fix: 'See the detail below. It names what Mistel could not do.',
    actions: [],
    severity: 'blocker',
    step: fallbackStep,
    detail,
  };
}

export function studioError(e: unknown): string {
  const raw =
    e && typeof e === 'object' && 'message' in e && typeof (e as { message: unknown }).message === 'string'
      ? (e as { message: string }).message
      : String(e);
  return raw.replace(/^(value|io|key|port|module|release|keychain)\.error:\s*/i, '').trim();
}

/** Tauri-backed Studio commands (app/src-tauri/src/studio.rs). */
export const tauriStudio: StudioBackend = {
  targets: () => invoke<TargetInfo[]>('studio_targets'),
  verify: (path, dump, trust, rootKey = null, revoked = null, atDate = null) =>
    invoke<UniversalVerifyReport>('studio_verify', {
      path,
      dump,
      trust,
      rootKey: rootKey ?? null,
      revoked: revoked ?? null,
      atDate: atDate ?? null,
    }),
  exportProject: (target, projectDir, outputPath, dryRun) =>
    invoke<UniversalExportReport>('studio_export', { target, projectDir, outputPath, dryRun }),
  exportSignedProject: (target, projectDir, outputPath, keyId, dryRun, certPath = null) =>
    invoke<UniversalExportReport>('studio_export_signed', {
      target,
      projectDir,
      outputPath,
      keyId,
      certPath: certPath ?? null,
      dryRun,
    }),
  inspectCert: (certPath, rootKey = null, revoked = null, atDate = null) =>
    invoke<CertificateInfo>('studio_inspect_cert', {
      certPath,
      rootKey: rootKey ?? null,
      revoked: revoked ?? null,
      atDate: atDate ?? null,
    }),
  compileProfile: (projectDir, outputPath = null) =>
    invoke<CompileProfileReport>('studio_compile_profile', {
      projectDir,
      outputPath: outputPath ?? null,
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
  dumpLinkSet: (projectDir, dumpDir) => invoke<StudioProjectInfo>('studio_dump_link_set', { projectDir, dumpDir }),
  dumpLinkClear: (projectDir) => invoke<StudioProjectInfo>('studio_dump_link_clear', { projectDir }),
  readImage: (path) => invoke<string>('studio_read_image', { path }),
  compatAddReport: (projectDir, report: DeviceReportDraft) =>
    invoke<string>('studio_compat_add_report', { projectDir, report }),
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
  runtimeLoad: (projectDir) => invoke<RuntimeConfigDoc>('studio_runtime_load', { projectDir }),
  runtimeSave: (projectDir, config) => invoke<RuntimeSaveReport>('studio_runtime_save', { projectDir, config }),
  patchesCheck: (projectDir, dumpDir) => invoke<PatchesCheckReport>('studio_patches_check', { projectDir, dumpDir }),
  patchesSave: (projectDir, tomlText, dumpDir) =>
    invoke<PatchesCheckReport>('studio_patches_save', { projectDir, tomlText, dumpDir }),
  recompEnvGet: () => invoke<RecompEnvConfig>('studio_recomp_env_get'),
  recompEnvSet: (env) => invoke<RecompEnvConfig>('studio_recomp_env_set', { env }),
  recompEngines: () => invoke<EngineDescriptor[]>('studio_recomp_engines'),
  recompConnectEngine: (opts: ConnectEngineOptions) =>
    invoke<ConnectEngineReport>('studio_recomp_connect_engine', { opts }),
  toolchainStatus: () => invoke<ToolchainStatus>('studio_toolchain_status'),
  toolchainInstall: (engineId) => invoke<ToolchainInstallResult>('studio_toolchain_install', { engineId }),
  toolchainCancel: () => invoke<boolean>('studio_toolchain_cancel'),
  recompDoctor: () => invoke<RecompDoctorReport>('studio_recomp_doctor'),
  recompBuildImporter: (opts: RecompBuildImporterOptions) =>
    invoke<RecompBuildImporterReport>('studio_recomp_build_importer', { opts }),
  recompProbe: (inputs) => invoke<RecompProbeReport>('studio_recomp_probe', { inputs }),
  recompIngest: (opts) => invoke<RecompIngestReport>('studio_recomp_ingest', { opts }),
  recompSurvey: (opts) => invoke<RecompSurveyReport>('studio_recomp_survey', { opts }),
  recompPack: (opts) => invoke<RecompPackReport>('studio_recomp_pack', { opts }),
  recompPortUpdate: (opts: RecompPortUpdateOptions) =>
    invoke<RecompPortUpdateReport>('studio_recomp_port_update', { opts }),
  recompDiagnose: (opts) => invoke<RecompDiagnoseReport>('studio_recomp_diagnose', { opts }),
  recompNext: (projectDir, workDir) => invoke<RecompGuideReport>('studio_recomp_next', { projectDir, workDir }),
};
