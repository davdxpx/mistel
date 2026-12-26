//! Application state, navigation routes, setup state machine, keyboard input focus, and
//! typed UI state for all Mistel Player & Studio screens.

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::Receiver;
use std::sync::Arc;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use mistel_core::content_patch::{ContentListReport, ContentMergeReport};
use mistel_core::display_plan::DisplayPlanReport;
use mistel_core::dump::DumpReport;
use mistel_core::kit_verify::KitDiffReport;
use mistel_core::kit_workflows::{
    DerivedCompatFeatures, FpsWorkflowReport, OptionsWorkflowReport, ScreenWorkflowReport,
};
use mistel_core::lab::{LabPullReport, LabPushReport, LabTarget, SmokeReport};
use mistel_core::library::Index;
use mistel_core::profile_edit::{PatchesCheckReport, RuntimeConfigDoc};
use mistel_core::recomp::{
    load_recomp_env, recomp_connect_engine, ConnectEngineOptions, RecompDiagnoseReport,
    RecompIngestReport, RecompProbeReport, RecompSurveyReport, SystemRecompRunner,
};
use mistel_core::targets::{UniversalExportReport, UniversalVerifyReport};
use mistel_runtime::convert::{ConvertState, DumpInfo, Found, JobResult};
use mistel_runtime::device::{self, Discovery, TestState};
use mistel_runtime::editor::{self, Check, EditorState, Parsed};
use mistel_runtime::engines::{list_engines, EngineEntry};
use mistel_runtime::library::{PackDetails, Runs};
use mistel_runtime::port::{PortState, PortView};
use mistel_runtime::release::{Opened as ReleaseOpened, Preview as ReleasePreview};
use mistel_runtime::settings::{
    self, AppMode, Density, KeyRow, KeychainState, MotionMode, Settings, ThemeMode, TrustedKey,
    UpdateChannel, UpdateSchedule,
};
use mistel_runtime::studio::{StudioAdbStatus, StudioProjectInfo};
use mistel_runtime::toolchain::{inspect_status, ToolchainInstallControl, ToolchainStatus};
use mistel_runtime::updater::{self, UpdateCheckResult, UpdateInstallGuard, DEFAULT_UPDATE_PUBKEY};
use mistel_runtime::AppPaths;

use crate::assets::FontSet;
use crate::components::Fit;
use crate::text_input::TextField;

/// Top-level visual stage of Mistel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppStage {
    Setup,
    MorphToShell { started_at: Instant },
    MorphToSetup { started_at: Instant },
    Shell,
}

/// Navigation screens available inside the main shell.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScreenId {
    Projects,
    Library,
    Packs,
    Editor,
    Tools,
    Devices,
    Settings,
}

impl ScreenId {
    pub fn label(self) -> &'static str {
        match self {
            ScreenId::Projects => "Projects",
            ScreenId::Library => "Library",
            ScreenId::Packs => "Packs & Kits",
            ScreenId::Editor => "Cheat Editor",
            ScreenId::Tools => "Tools",
            ScreenId::Devices => "Devices",
            ScreenId::Settings => "Settings",
        }
    }

    pub fn for_mode(mode: AppMode) -> &'static [ScreenId] {
        match mode {
            AppMode::Player => &[ScreenId::Library, ScreenId::Packs, ScreenId::Devices],
            AppMode::Studio => &[
                ScreenId::Projects,
                ScreenId::Library,
                ScreenId::Editor,
                ScreenId::Tools,
                ScreenId::Devices,
            ],
        }
    }

    pub fn default_for_mode(mode: AppMode) -> ScreenId {
        match mode {
            AppMode::Player => ScreenId::Library,
            AppMode::Studio => ScreenId::Projects,
        }
    }
}

/// Settings subsections.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsSection {
    Workspace,
    Engines,
    Devices,
    Signing,
    Appearance,
    Updates,
    About,
}

impl SettingsSection {
    pub const ALL: &'static [SettingsSection] = &[
        SettingsSection::Workspace,
        SettingsSection::Engines,
        SettingsSection::Devices,
        SettingsSection::Signing,
        SettingsSection::Appearance,
        SettingsSection::Updates,
        SettingsSection::About,
    ];

    pub fn label(self) -> &'static str {
        match self {
            SettingsSection::Workspace => "Workspace & Storage",
            SettingsSection::Engines => "Engines & Toolchain",
            SettingsSection::Devices => "Devices & Lab",
            SettingsSection::Signing => "Signing & Trust",
            SettingsSection::Appearance => "Appearance & Motion",
            SettingsSection::Updates => "Updates",
            SettingsSection::About => "About & Credits",
        }
    }
}

/// Ordered step descriptors for the 40/60 global setup.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SetupStep {
    Welcome,
    Workspace,
    Engines,
    Ready,
}

impl SetupStep {
    pub fn list_for_mode(mode: AppMode) -> &'static [SetupStep] {
        match mode {
            AppMode::Player => &[SetupStep::Welcome, SetupStep::Workspace, SetupStep::Ready],
            AppMode::Studio => &[
                SetupStep::Welcome,
                SetupStep::Workspace,
                SetupStep::Engines,
                SetupStep::Ready,
            ],
        }
    }

    pub fn rail_label(self) -> &'static str {
        match self {
            SetupStep::Welcome => "Mode & Look",
            SetupStep::Workspace => "Workspace",
            SetupStep::Engines => "Engines & Tools",
            SetupStep::Ready => "Device & Ready",
        }
    }

    pub fn headline(self) -> &'static str {
        match self {
            SetupStep::Welcome => "Build, tune, and play without clutter.",
            SetupStep::Workspace => "Keep private game files apart from your work.",
            SetupStep::Engines => "Pick your target engine and build tools.",
            SetupStep::Ready => "Ready on this machine.",
        }
    }

    pub fn summary(self, mode: AppMode) -> &'static str {
        match (self, mode) {
            (SetupStep::Welcome, _) => {
                "Choose whether Mistel opens as a calm player library or a full recompilation workbench. You can switch modes at any time."
            }
            (SetupStep::Workspace, AppMode::Player) => {
                "Point Mistel to your cheat and kit folder. Everything stays local on your PC unless you copy it to a device."
            }
            (SetupStep::Workspace, AppMode::Studio) => {
                "Private dumps, keys, and caches stay in your local work folder. Shareable projects live cleanly in their own folder."
            }
            (SetupStep::Engines, _) => {
                "Mistel separates the workbench from each target runtime. Install the isolated toolchain or connect a local engine checkout."
            }
            (SetupStep::Ready, _) => {
                "Your folders, theme, and local checks are in place. Launch Mistel or jump back to adjust any step."
            }
        }
    }
}

/// Focus target for single/multi-line `TextField` inputs across all screens.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(dead_code)]
pub enum InputId {
    LibrarySearch,
    LibraryTargetName,
    LibraryTargetPath,
    PacksFilter,
    EditorSource,
    EditorFormName,
    EditorDisasmAddr,
    ToolsConvertSearch,
    ToolsPortBuild,
    ToolsReleaseVersion,
    ToolsReleaseChangelog,
    ToolsVerifyPath,
    ToolsDiffNew,
    DevicesAddress,
    DevicesPairCode,
    DevicesPushTitle,
    SettingsKeyName,
    SettingsKeyPass,
    SettingsTrustText,
    ProjectsDumpDir,
    ProjectsOutDir,
    ProjectsTitleId,
    ProjectsGameName,
    ProjectsWorkDir,
    ProjectsRecipePath,
    ProjectsDisplayAspect,
    ProjectsDisplayLayout,
    ProjectsFpsLimit,
    ProjectsFpsMax,
    ProjectsFpsMin,
    ProjectsFpsModes,
    ProjectsOptionsGpu,
    ProjectsOptionsDriver,
    ProjectsScreenMinAspect,
    ProjectsScreenMaxAspect,
    ProjectsSmokeArgs,
    ProjectsPackUpdateVersion,
    ProjectsExportPath,
    ProjectsFileEditor,
    ProjectsPatchId,
    ProjectsPatchModule,
    ProjectsPatchOffset,
    ProjectsPatchBuilds,
    ProjectsPatchExpect,
    ProjectsPatchNote,
    ProjectsContentId,
    ProjectsContentTarget,
    ProjectsContentKey,
    ProjectsContentValue,
    ProjectsCompatDevice,
    ProjectsCompatDriver,
    ProjectsCompatFps,
    ProjectsCompatNotes,
    DrawerSearch,
}

#[derive(Debug, Clone)]
pub struct ToastState {
    pub kind: Fit,
    pub message: String,
    pub gen: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LibraryFitFilter {
    All,
    Ok,
    Warn,
    Bad,
}

pub struct LibraryUiState {
    pub index: Option<Index>,
    pub scanning: bool,
    pub scan_progress: (usize, usize),
    pub scan_error: Option<String>,
    pub selected_idx: Option<usize>,
    pub fit_filter: LibraryFitFilter,
    pub search: TextField,
    pub target_name: TextField,
    pub target_path: TextField,
    pub copying: bool,
    pub copy_msg: Option<String>,
}

impl Default for LibraryUiState {
    fn default() -> Self {
        Self {
            index: None,
            scanning: false,
            scan_progress: (0, 0),
            scan_error: None,
            selected_idx: None,
            fit_filter: LibraryFitFilter::All,
            search: TextField::new("Filter library by game, ID or file..."),
            target_name: TextField::new("Target name (e.g. SD card)"),
            target_path: TextField::new("Destination folder path"),
            copying: false,
            copy_msg: None,
        }
    }
}

pub struct PacksUiState {
    pub selected_pack_idx: Option<usize>,
    pub details: Option<PackDetails>,
    pub pack_error: Option<String>,
    pub selected_file_idx: usize,
    pub loading: bool,
    pub filter: TextField,
}

impl Default for PacksUiState {
    fn default() -> Self {
        Self {
            selected_pack_idx: None,
            details: None,
            pack_error: None,
            selected_file_idx: 0,
            loading: false,
            filter: TextField::new("Filter packs or embedded files..."),
        }
    }
}

static NEXT_EDITOR_TAB_ID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

pub fn next_editor_tab_id() -> u64 {
    NEXT_EDITOR_TAB_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

pub struct EditorTab {
    pub id: u64,
    pub path: Option<PathBuf>,
    pub title: String,
    pub dirty: bool,
    pub source: TextField,
    pub source_vscroll: gpui::ScrollHandle,
    pub source_hscroll: gpui::ScrollHandle,
    pub parsed: Option<Parsed>,
    pub selected_cheat: usize,
    pub check: Option<Check>,
}

impl EditorTab {
    pub fn new_untitled() -> Self {
        let sample = concat!(
            "format = \"mncf/1\"\n",
            "name = \"Untitled cheats\"\n\n",
            "[game]\n",
            "platform = \"switch\"\n",
            "id = \"0100000000010000\"\n",
            "name = \"Untitled Game\"\n\n",
            "[builds.\"1.0.0\"]\n",
            "modules = { main = \"0000000000000000\" }\n\n",
            "[[cheat]]\n",
            "id = \"example-cheat\"\n",
            "name = \"Example Cheat\"\n",
            "group = \"Player\"\n",
            "run = \"on\"\n\n",
            "  [[cheat.write]]\n",
            "  at = { module = \"main\", offsets = { \"1.0.0\" = 0x1000 } }\n",
            "  type = \"u32\"\n",
            "  value = 1\n",
        );
        let parsed = Some(editor::parse(sample));
        Self {
            id: next_editor_tab_id(),
            path: None,
            title: "untitled.mncf".to_string(),
            dirty: false,
            source: TextField::new("Write .mncf source...")
                .multiline()
                .with_value(sample),
            source_vscroll: gpui::ScrollHandle::new(),
            source_hscroll: gpui::ScrollHandle::new(),
            parsed,
            selected_cheat: 0,
            check: None,
        }
    }
}

pub struct EditorUiState {
    pub tabs: Vec<EditorTab>,
    pub active_tab: usize,
    pub form_mode: bool,
    pub form_name: TextField,
    pub disasm_addr: TextField,
    pub disasm_lines: Vec<String>,
    pub checking: bool,
    pub last_error: Option<String>,
}

impl Default for EditorUiState {
    fn default() -> Self {
        Self {
            tabs: vec![EditorTab::new_untitled()],
            active_tab: 0,
            form_mode: true,
            form_name: TextField::new("Cheat display name").with_value("Example Cheat"),
            disasm_addr: TextField::new("0x0").with_value("0x0"),
            disasm_lines: Vec::new(),
            checking: false,
            last_error: None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolsTab {
    Convert,
    Port,
    Release,
    Verify,
}

pub struct ToolsUiState {
    pub tab: ToolsTab,
    pub convert_sources: Vec<Found>,
    pub convert_dumps: Vec<DumpInfo>,
    pub convert_result: Option<JobResult>,
    pub convert_progress: (usize, usize),
    pub convert_busy: bool,
    pub convert_search: TextField,
    pub port_source: Option<PathBuf>,
    pub port_old_main: Option<PathBuf>,
    pub port_new_main: Option<PathBuf>,
    pub port_view: Option<PortView>,
    pub port_takes: Vec<bool>,
    pub port_stage: Option<String>,
    pub port_busy: bool,
    pub port_build: TextField,
    pub release_source: Option<PathBuf>,
    pub release_opened: Option<ReleaseOpened>,
    pub release_preview: Option<ReleasePreview>,
    pub release_out_dir: Option<PathBuf>,
    pub release_key_id: Option<String>,
    pub release_busy: bool,
    pub release_version: TextField,
    pub release_changelog: TextField,
    pub verify_path: TextField,
    pub diff_new_path: TextField,
    pub verify_report: Option<UniversalVerifyReport>,
    pub diff_report: Option<KitDiffReport>,
    pub last_error: Option<String>,
}

impl Default for ToolsUiState {
    fn default() -> Self {
        Self {
            tab: ToolsTab::Convert,
            convert_sources: Vec::new(),
            convert_dumps: Vec::new(),
            convert_result: None,
            convert_progress: (0, 0),
            convert_busy: false,
            convert_search: TextField::new("Filter converted entries..."),
            port_source: None,
            port_old_main: None,
            port_new_main: None,
            port_view: None,
            port_takes: Vec::new(),
            port_stage: None,
            port_busy: false,
            port_build: TextField::new("Target version (e.g. 1.2.0)"),
            release_source: None,
            release_opened: None,
            release_preview: None,
            release_out_dir: None,
            release_key_id: None,
            release_busy: false,
            release_version: TextField::new("Next version (e.g. 0.2.0)"),
            release_changelog: TextField::new("Release notes for this update"),
            verify_path: TextField::new("Path to .pnk, .mnmf, .mncf, or .mncp"),
            diff_new_path: TextField::new("Path to new .pnk artifact for diff"),
            verify_report: None,
            diff_report: None,
            last_error: None,
        }
    }
}

pub struct DevicesUiState {
    pub discovery: Option<Discovery>,
    pub adb_status: StudioAdbStatus,
    pub selected_serial: Option<String>,
    pub device_state: Option<TestState>,
    pub installing_adb: bool,
    pub busy: bool,
    pub address: TextField,
    pub pair_code: TextField,
    pub push_title: TextField,
    pub last_error: Option<String>,
}

impl Default for DevicesUiState {
    fn default() -> Self {
        Self {
            discovery: None,
            adb_status: StudioAdbStatus {
                found: false,
                path: None,
                managed: false,
                looked: Vec::new(),
            },
            selected_serial: None,
            device_state: None,
            installing_adb: false,
            busy: false,
            address: TextField::new("<device ip>:<port> or host:port"),
            pair_code: TextField::new("6-digit Wi-Fi pairing code"),
            push_title: TextField::new("Game title ID filter (optional)"),
            last_error: None,
        }
    }
}

#[derive(Debug, Clone)]
pub enum ResizeDrag {
    Inspector {
        start_x: f32,
        start_w: f32,
    },
    Explorer {
        start_x: f32,
        start_w: f32,
    },
    Drawer {
        start_y: f32,
        start_h: f32,
    },
    ScrollbarV {
        handle: gpui::ScrollHandle,
        start_mouse_y: f32,
        start_scroll_y: f32,
        max_y: f32,
        travel: f32,
    },
    ScrollbarH {
        handle: gpui::ScrollHandle,
        start_mouse_x: f32,
        start_scroll_x: f32,
        max_x: f32,
        travel: f32,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatusPopover {
    Devices,
    SigningKey,
    Dumps,
    Version,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProjectDialogKind {
    SurveyIngest,
    BuildPack,
    SmokeTest,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AppDialog {
    DeviceConnected {
        serial: String,
        model: String,
        is_wifi: bool,
    },
    NewProject,
    ProjectAction(ProjectDialogKind),
    QuickKeyCreate,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DrawerTab {
    Output,
    Changes,
    Device,
    Problems,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogLevelFilter {
    All,
    Warn,
    Error,
}

#[derive(Debug, Clone)]
pub struct ActivityEntry {
    pub at: String,
    pub level: Fit,
    pub source: String,
    pub message: String,
}

#[derive(Debug, Clone)]
pub struct FileChangeEvent {
    pub rel_path: String,
    pub kind: &'static str,
    pub at: String,
}

#[derive(Debug, Clone)]
#[allow(dead_code)]
pub struct ProjectFileNode {
    pub rel_path: String,
    pub name: String,
    pub is_dir: bool,
    pub depth: usize,
    pub size_bytes: u64,
    pub modified_recently: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorkspaceTab {
    FilePreview,
    Profile,
    Patches,
    Display,
    Content,
    Lab,
}

#[derive(Debug, Clone)]
#[allow(dead_code)]
pub struct ExportPreflight {
    pub tree_ok: bool,
    pub tree_error: Option<String>,
    pub file_count: usize,
    pub unpacked_bytes: usize,
    pub out_outside_ok: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LastConsoleAction {
    Survey,
    BuildPack,
    SmokeTest,
    Diagnose,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NewProjectSource {
    GameFiles,
    Blank,
    DecryptedDump,
}

#[allow(dead_code)]
pub struct ProjectsUiState {
    pub phase: usize,
    pub project: Option<StudioProjectInfo>,
    pub tree_files: Vec<ProjectFileNode>,
    pub open_file: Option<String>,
    pub file_preview: String,
    pub file_editor: TextField,
    pub file_editor_vscroll: gpui::ScrollHandle,
    pub file_editor_hscroll: gpui::ScrollHandle,
    pub file_dirty: bool,
    pub file_external_conflict: bool,
    pub file_saved_flash: bool,
    pub workspace_tab: WorkspaceTab,
    pub release_studio_open: bool,
    pub recent_projects: Vec<PathBuf>,
    pub new_proj_engine: String,
    pub new_proj_step: usize,
    pub new_proj_source: NewProjectSource,
    pub new_proj_inputs: Vec<PathBuf>,
    pub pack_update_inputs: Vec<PathBuf>,
    pub pack_update_version: TextField,
    pub pack_any_version: bool,
    pub pack_code_only: bool,
    pub pack_dry_run: bool,
    pub smoke_dry_run: bool,
    pub export_target: String,
    pub export_out_path: TextField,
    pub export_cert_path: Option<PathBuf>,
    pub export_preflight: Option<ExportPreflight>,
    pub export_preview: Option<UniversalExportReport>,
    pub export_verify: Option<UniversalVerifyReport>,
    pub export_busy: bool,
    pub file_snapshot: BTreeMap<String, (u64, u64)>,
    pub selected_target_id: Option<String>,
    pub dump_report: Option<DumpReport>,
    pub survey_report: Option<RecompSurveyReport>,
    pub probe_report: Option<RecompProbeReport>,
    pub ingest_report: Option<RecompIngestReport>,
    pub diagnose_report: Option<RecompDiagnoseReport>,
    pub display_plan: Option<DisplayPlanReport>,
    pub content_list: Option<ContentListReport>,
    pub content_preview: Option<ContentMergeReport>,
    pub lab_targets: Vec<LabTarget>,
    pub smoke_report: Option<SmokeReport>,
    pub runtime_cfg: Option<RuntimeConfigDoc>,
    pub fps_limit: TextField,
    pub fps_limit_max: TextField,
    pub fps_limit_min: TextField,
    pub fps_modes: TextField,
    pub fps_present_interval: String,
    pub fps_audio_clock: String,
    pub fps_report: Option<FpsWorkflowReport>,
    pub options_gpu: TextField,
    pub options_driver: TextField,
    pub options_report: Option<OptionsWorkflowReport>,
    pub compat_features: Option<DerivedCompatFeatures>,
    pub patches_check: Option<PatchesCheckReport>,
    pub patch_add_open: bool,
    pub patch_op_kind: String,
    pub patch_id: TextField,
    pub patch_module: TextField,
    pub patch_offset: TextField,
    pub patch_builds: TextField,
    pub patch_aspect_formula: String,
    pub patch_expect: TextField,
    pub patch_note: TextField,
    pub selected_patch_idx: Option<usize>,
    pub display_mode: String,
    pub display_safe_insets: bool,
    pub display_half_aspect: bool,
    pub screen_grade: String,
    pub screen_min_aspect: TextField,
    pub screen_max_aspect: TextField,
    pub screen_report: Option<ScreenWorkflowReport>,
    pub content_create_open: bool,
    pub content_layer: String,
    pub content_kind: String,
    pub content_id: TextField,
    pub content_target: TextField,
    pub content_key: TextField,
    pub content_value: TextField,
    pub selected_recipe_idx: Option<usize>,
    pub lab_push_report: Option<LabPushReport>,
    pub lab_pull_report: Option<LabPullReport>,
    pub lab_compat_open: bool,
    pub lab_compat_status: String,
    pub lab_compat_device: TextField,
    pub lab_compat_driver: TextField,
    pub lab_compat_fps: TextField,
    pub lab_compat_notes: TextField,
    pub last_built_artifact: Option<PathBuf>,
    pub busy: bool,
    pub log_lines: Vec<String>,
    pub last_error: Option<String>,
    pub dump_dir: TextField,
    pub out_dir: TextField,
    pub title_id: TextField,
    pub game_name: TextField,
    pub work_dir: TextField,
    pub recipe_path: TextField,
    pub display_aspect: TextField,
    pub display_layout_path: TextField,
    pub smoke_args: TextField,
}

impl Default for ProjectsUiState {
    fn default() -> Self {
        Self {
            phase: 0,
            project: None,
            tree_files: Vec::new(),
            open_file: None,
            file_preview: String::new(),
            file_editor: TextField::new("Select a file on the left to edit...").multiline(),
            file_editor_vscroll: gpui::ScrollHandle::new(),
            file_editor_hscroll: gpui::ScrollHandle::new(),
            file_dirty: false,
            file_external_conflict: false,
            file_saved_flash: false,
            workspace_tab: WorkspaceTab::FilePreview,
            release_studio_open: false,
            recent_projects: Vec::new(),
            new_proj_engine: "peanuts".to_string(),
            new_proj_step: 0,
            new_proj_source: NewProjectSource::GameFiles,
            new_proj_inputs: Vec::new(),
            pack_update_inputs: Vec::new(),
            pack_update_version: TextField::new("Auto (latest) or update integer e.g. 65536"),
            pack_any_version: true,
            pack_code_only: false,
            pack_dry_run: false,
            smoke_dry_run: false,
            export_target: "peanuts".to_string(),
            export_out_path: TextField::new("Output archive path (.pnk)"),
            export_cert_path: None,
            export_preflight: None,
            export_preview: None,
            export_verify: None,
            export_busy: false,
            file_snapshot: BTreeMap::new(),
            selected_target_id: None,
            dump_report: None,
            survey_report: None,
            probe_report: None,
            ingest_report: None,
            diagnose_report: None,
            display_plan: None,
            content_list: None,
            content_preview: None,
            lab_targets: Vec::new(),
            smoke_report: None,
            runtime_cfg: None,
            fps_limit: TextField::new("0").with_value("0"),
            fps_limit_max: TextField::new("0").with_value("0"),
            fps_limit_min: TextField::new("0").with_value("0"),
            fps_modes: TextField::new("30,60,120"),
            fps_present_interval: "game".to_string(),
            fps_audio_clock: "frames".to_string(),
            fps_report: None,
            options_gpu: TextField::new("GPU name").with_value("Adreno (TM) 740"),
            options_driver: TextField::new("Driver name").with_value("Turnip 25.0.0"),
            options_report: None,
            compat_features: None,
            patches_check: None,
            patch_add_open: false,
            patch_op_kind: "nop".to_string(),
            patch_id: TextField::new("Patch rule ID (e.g. frame-step-fix)"),
            patch_module: TextField::new("Module (e.g. main)").with_value("main"),
            patch_offset: TextField::new("0x112691C"),
            patch_builds: TextField::new("Build ID(s) or versions, comma-separated"),
            patch_aspect_formula: "ratio".to_string(),
            patch_expect: TextField::new("Hex bytes (e.g. 1F 20 03 D5)"),
            patch_note: TextField::new("Optional note about this patch site"),
            selected_patch_idx: None,
            display_mode: "handheld".to_string(),
            display_safe_insets: false,
            display_half_aspect: false,
            screen_grade: "full".to_string(),
            screen_min_aspect: TextField::new("1.0").with_value("1.0"),
            screen_max_aspect: TextField::new("2.4").with_value("2.4"),
            screen_report: None,
            content_create_open: false,
            content_layer: "kit_content".to_string(),
            content_kind: "msbt".to_string(),
            content_id: TextField::new("Recipe ID (e.g. aspect-hud-fix)"),
            content_target: TextField::new("RomFS path (e.g. Message/Common.msbt)"),
            content_key: TextField::new("Entry key / path"),
            content_value: TextField::new("New value or string"),
            selected_recipe_idx: None,
            lab_push_report: None,
            lab_pull_report: None,
            lab_compat_open: false,
            lab_compat_status: "playable".to_string(),
            lab_compat_device: TextField::new("Device model (e.g. AYN Thor)"),
            lab_compat_driver: TextField::new("Driver (e.g. Turnip Gen8 v39)"),
            lab_compat_fps: TextField::new("Average FPS (e.g. 30.0)"),
            lab_compat_notes: TextField::new("Short test notes"),
            last_built_artifact: None,
            busy: false,
            log_lines: Vec::new(),
            last_error: None,
            dump_dir: TextField::new("Path to decrypted dump folder (ExeFS + RomFS)"),
            out_dir: TextField::new("New project output directory"),
            title_id: TextField::new("16-hex Title ID"),
            game_name: TextField::new("Game name"),
            work_dir: TextField::new("Recompilation workspace dir"),
            recipe_path: TextField::new("Path to content recipe or target file"),
            display_aspect: TextField::new("21:9 or 16:10").with_value("21:9"),
            display_layout_path: TextField::new("Optional panes.json or .bflyt/.szs!layout.bflyt"),
            smoke_args: TextField::new("Smoke duration in seconds").with_value("20"),
        }
    }
}

pub struct SettingsUiState {
    pub key_rows: Vec<KeyRow>,
    pub trust_list: Vec<TrustedKey>,
    pub key_name: TextField,
    pub key_pass: TextField,
    pub trust_text: TextField,
    pub toolchain_installing: bool,
    pub toolchain_log: Vec<String>,
    pub toolchain_stage: Option<String>,
    pub toolchain_progress: (u64, u64),
    pub update_installing: bool,
    pub update_progress: Option<(u64, Option<u64>)>,
    pub downloaded_update_path: Option<PathBuf>,
    pub update_log: Vec<String>,
}

impl Default for SettingsUiState {
    fn default() -> Self {
        Self {
            key_rows: Vec::new(),
            trust_list: Vec::new(),
            key_name: TextField::new("Author label (e.g. David)"),
            key_pass: TextField::new("Backup passphrase").secret(),
            trust_text: TextField::new("Paste public key (kid / base64)..."),
            toolchain_installing: false,
            toolchain_log: Vec::new(),
            toolchain_stage: None,
            toolchain_progress: (0, 0),
            update_installing: false,
            update_progress: None,
            downloaded_update_path: None,
            update_log: Vec::new(),
        }
    }
}

/// Command action surfaced in the `Ctrl+K` palette.
#[derive(Debug, Clone, PartialEq, Eq)]
#[allow(dead_code)]
pub struct PaletteAction {
    pub id: &'static str,
    pub label: &'static str,
    pub category: &'static str,
    pub shortcut: Option<&'static str>,
}

#[allow(dead_code)]
pub fn palette_actions() -> Vec<PaletteAction> {
    vec![
        PaletteAction {
            id: "go-projects",
            label: "Go to Projects",
            category: "Navigate",
            shortcut: None,
        },
        PaletteAction {
            id: "go-library",
            label: "Go to Library",
            category: "Navigate",
            shortcut: None,
        },
        PaletteAction {
            id: "go-packs",
            label: "Go to Packs & Kits",
            category: "Navigate",
            shortcut: None,
        },
        PaletteAction {
            id: "go-editor",
            label: "Go to Cheat Editor",
            category: "Navigate",
            shortcut: None,
        },
        PaletteAction {
            id: "go-tools",
            label: "Go to Tools",
            category: "Navigate",
            shortcut: None,
        },
        PaletteAction {
            id: "go-devices",
            label: "Go to Devices",
            category: "Navigate",
            shortcut: None,
        },
        PaletteAction {
            id: "go-settings",
            label: "Open Settings",
            category: "Navigate",
            shortcut: None,
        },
        PaletteAction {
            id: "scan-library",
            label: "Rescan Library Folders",
            category: "Library",
            shortcut: None,
        },
        PaletteAction {
            id: "mode-toggle",
            label: "Switch Player / Studio mode",
            category: "Mode",
            shortcut: None,
        },
        PaletteAction {
            id: "theme-toggle",
            label: "Toggle Light (Paper) / Dark (Deep Olive)",
            category: "Look",
            shortcut: None,
        },
        PaletteAction {
            id: "check-updates",
            label: "Check for Mistel updates",
            category: "Updates",
            shortcut: None,
        },
        PaletteAction {
            id: "rerun-setup",
            label: "Run setup assistant again",
            category: "Setup",
            shortcut: None,
        },
    ]
}

#[allow(dead_code)]
pub fn filter_palette_actions(query: &str) -> Vec<PaletteAction> {
    let q = query.trim().to_ascii_lowercase();
    let all = palette_actions();
    if q.is_empty() {
        return all;
    }
    all.into_iter()
        .filter(|a| {
            a.label.to_ascii_lowercase().contains(&q)
                || a.category.to_ascii_lowercase().contains(&q)
        })
        .collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PaletteGroup {
    ProjectFiles,
    OpenTabs,
    Library,
    Screens,
    Commands,
}

impl PaletteGroup {
    pub fn label(self) -> &'static str {
        match self {
            PaletteGroup::ProjectFiles => "Project files",
            PaletteGroup::OpenTabs => "Open tabs",
            PaletteGroup::Library => "Library",
            PaletteGroup::Screens => "Screens",
            PaletteGroup::Commands => "Commands",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PaletteTarget {
    ProjectFile(String),
    EditorTab(usize),
    LibraryFile(usize),
    Screen(ScreenId),
    Command(&'static str),
}

#[derive(Debug, Clone)]
pub struct PaletteEntry {
    pub group: PaletteGroup,
    pub label: String,
    pub subtitle: Option<String>,
    pub icon: crate::icons::Icon,
    pub shortcut: Option<&'static str>,
    pub target: PaletteTarget,
    pub match_indices: Vec<usize>,
}

fn is_match_boundary(chars: &[char], idx: usize) -> bool {
    if idx == 0 {
        return true;
    }
    matches!(
        chars[idx - 1],
        ' ' | '/' | '\\' | '_' | '-' | '.' | ':' | '&'
    )
}

/// Case-insensitive fuzzy match returning `(score, 0-based char indices into text)`.
pub fn fuzzy_match(query: &str, text: &str) -> Option<(i32, Vec<usize>)> {
    let q_chars: Vec<char> = query
        .trim()
        .chars()
        .map(|c| c.to_lowercase().next().unwrap_or(c))
        .collect();
    if q_chars.is_empty() {
        return Some((0, Vec::new()));
    }
    let text_chars: Vec<char> = text.chars().collect();
    let text_lower: Vec<char> = text_chars
        .iter()
        .map(|&c| c.to_lowercase().next().unwrap_or(c))
        .collect();

    if q_chars.len() > text_lower.len() {
        return None;
    }

    if let Some(pos) = text_lower.windows(q_chars.len()).position(|w| w == q_chars) {
        let bonus = if pos == 0 {
            300
        } else if is_match_boundary(&text_chars, pos) {
            180
        } else {
            80
        };
        let score = 1000 + bonus - (text_chars.len() as i32);
        return Some((score, (pos..pos + q_chars.len()).collect()));
    }

    let mut hits = Vec::with_capacity(q_chars.len());
    let mut qi = 0usize;
    let mut prev_hit: Option<usize> = None;
    let mut score = 200i32;

    for (ti, &tc) in text_lower.iter().enumerate() {
        if qi < q_chars.len() && tc == q_chars[qi] {
            if let Some(prev) = prev_hit {
                if ti == prev + 1 {
                    score += 32;
                } else {
                    score -= ((ti - prev - 1) as i32) * 2;
                }
            } else if ti == 0 {
                score += 25;
            }
            if is_match_boundary(&text_chars, ti) {
                score += 20;
            }
            hits.push(ti);
            prev_hit = Some(ti);
            qi += 1;
        }
    }

    if qi == q_chars.len() {
        score -= text_chars.len() as i32;
        Some((score, hits))
    } else {
        None
    }
}

/// Root Mistel desktop state held inside the main GPUI entity.
pub struct MistelState {
    pub paths: AppPaths,
    pub fonts: FontSet,
    pub settings: Settings,
    pub stage: AppStage,
    pub setup_step_idx: usize,
    pub setup_anim_gen: u64,
    pub screen: ScreenId,
    pub screen_anim_gen: u64,
    pub settings_section: SettingsSection,
    pub engines: Vec<EngineEntry>,
    pub toolchain: ToolchainStatus,
    pub adb_path: Option<String>,
    pub keychain: KeychainState,
    pub key_count: usize,
    pub update_checking: bool,
    pub update_result: Option<UpdateCheckResult>,
    pub update_error: Option<String>,
    pub palette_open: bool,
    pub palette_query: String,
    pub palette_selected: usize,
    pub active_input: Option<InputId>,
    pub caret_last_activity: Instant,
    pub toast: Option<ToastState>,
    pub toast_seq: u64,
    pub sidebar_collapsed: bool,
    pub sidebar_brand_hovered: bool,
    pub inspector_width: f32,
    pub explorer_width: f32,
    pub drawer_open: bool,
    pub drawer_height: f32,
    pub drawer_tab: DrawerTab,
    pub drawer_filter: LogLevelFilter,
    pub drawer_search: TextField,
    pub console_running_label: Option<String>,
    pub console_cancel: Option<Arc<AtomicBool>>,
    pub console_stream_rx: Option<Receiver<(Fit, String, String)>>,
    pub last_console_action: Option<LastConsoleAction>,
    pub active_drag: Option<ResizeDrag>,
    pub active_signing_key: Option<String>,
    pub status_popover: Option<StatusPopover>,
    pub active_dialog: Option<AppDialog>,
    pub closing_dialog: Option<(AppDialog, Instant)>,
    pub closing_popover: Option<(StatusPopover, Instant)>,
    pub closing_palette: Option<Instant>,
    pub closing_toast: Option<(ToastState, Instant)>,
    pub closing_drawer: Option<Instant>,
    pub copied_tag: Option<String>,
    pub copy_seq: u64,
    pub newly_added_key_id: Option<String>,
    pub dialog_seq: u64,
    pub popover_seq: u64,
    pub known_device_serials: HashSet<String>,
    pub adb_watcher_seeded: bool,
    pub activity_log: Vec<ActivityEntry>,
    pub live_changes: Vec<FileChangeEvent>,
    pub watcher_active: bool,
    pub library_runs: Arc<Runs>,
    pub editor_state: Arc<EditorState>,
    pub convert_state: Arc<ConvertState>,
    pub port_state: Arc<PortState>,
    pub toolchain_ctrl: Arc<ToolchainInstallControl>,
    pub adb_install_ctrl: Arc<device::install::InstallControl>,
    pub update_install_ctrl: Arc<UpdateInstallGuard>,
    pub library_ui: LibraryUiState,
    pub packs_ui: PacksUiState,
    pub editor_ui: EditorUiState,
    pub tools_ui: ToolsUiState,
    pub devices_ui: DevicesUiState,
    pub projects_ui: ProjectsUiState,
    pub settings_ui: SettingsUiState,
}

impl MistelState {
    pub fn load(paths: AppPaths, fonts: FontSet) -> Self {
        let _ = paths.ensure_dirs();
        let settings = settings::load(&paths.config_dir).unwrap_or_default();
        let stage = if settings.setup_completed {
            AppStage::Shell
        } else {
            AppStage::Setup
        };
        let screen = ScreenId::default_for_mode(settings.app_mode);
        let mut st = Self {
            paths,
            fonts,
            settings,
            stage,
            setup_step_idx: 0,
            setup_anim_gen: 0,
            screen,
            screen_anim_gen: 0,
            settings_section: SettingsSection::Workspace,
            engines: Vec::new(),
            toolchain: ToolchainStatus {
                ready: false,
                micromamba_installed: false,
                env_installed: false,
                git_path: None,
                python_path: None,
                cmake_path: None,
                gcc_path: None,
                importer_path: None,
                engine_connected: false,
                keys_configured: false,
                toolchain_dir: String::new(),
                work_root: String::new(),
            },
            adb_path: None,
            keychain: KeychainState {
                ok: false,
                message: None,
            },
            key_count: 0,
            update_checking: false,
            update_result: None,
            update_error: None,
            palette_open: false,
            palette_query: String::new(),
            palette_selected: 0,
            active_input: None,
            caret_last_activity: Instant::now(),
            toast: None,
            toast_seq: 0,
            sidebar_collapsed: false,
            sidebar_brand_hovered: false,
            inspector_width: 340.0,
            explorer_width: 248.0,
            drawer_open: false,
            drawer_height: 220.0,
            drawer_tab: DrawerTab::Output,
            drawer_filter: LogLevelFilter::All,
            drawer_search: TextField::new("Filter log lines..."),
            console_running_label: None,
            console_cancel: None,
            console_stream_rx: None,
            last_console_action: None,
            active_drag: None,
            active_signing_key: None,
            status_popover: None,
            active_dialog: None,
            closing_dialog: None,
            closing_popover: None,
            closing_palette: None,
            closing_toast: None,
            closing_drawer: None,
            copied_tag: None,
            copy_seq: 0,
            newly_added_key_id: None,
            dialog_seq: 0,
            popover_seq: 0,
            known_device_serials: HashSet::new(),
            adb_watcher_seeded: false,
            activity_log: vec![ActivityEntry {
                at: utc_clock_hms(),
                level: Fit::Ok,
                source: "mistel".to_string(),
                message: "Workbench ready.".to_string(),
            }],
            live_changes: Vec::new(),
            watcher_active: true,
            library_runs: Arc::new(Runs::default()),
            editor_state: Arc::new(EditorState::default()),
            convert_state: Arc::new(ConvertState::default()),
            port_state: Arc::new(PortState::default()),
            toolchain_ctrl: Arc::new(ToolchainInstallControl::default()),
            adb_install_ctrl: Arc::new(device::install::InstallControl::default()),
            update_install_ctrl: Arc::new(UpdateInstallGuard::default()),
            library_ui: LibraryUiState::default(),
            packs_ui: PacksUiState::default(),
            editor_ui: EditorUiState::default(),
            tools_ui: ToolsUiState::default(),
            devices_ui: DevicesUiState::default(),
            projects_ui: ProjectsUiState::default(),
            settings_ui: SettingsUiState::default(),
        };
        st.projects_ui.recent_projects = st
            .settings
            .recent_projects
            .iter()
            .filter(|p| p.is_dir())
            .cloned()
            .collect();
        st.refresh_environment();
        st
    }

    pub fn refresh_environment(&mut self) {
        if let Ok(mut env) = load_recomp_env(&self.paths.config_dir) {
            if let Some(raw_active) = env
                .active_engine
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                let has_peanuts = env.engines.contains_key("peanuts")
                    || env
                        .peanuts_repo
                        .as_deref()
                        .is_some_and(|s| !s.trim().is_empty());
                if raw_active != "peanuts" && !env.engines.contains_key(raw_active) && has_peanuts {
                    env.active_engine = Some("peanuts".to_string());
                    let _ = mistel_core::recomp::save_recomp_env(&self.paths.config_dir, &env);
                }
            }
        }
        self.engines = list_engines(&self.paths.config_dir);
        self.toolchain = inspect_status(&self.paths.config_dir, &self.paths.data_dir);
        let managed_adb = device::install::managed_dir(&self.paths.data_dir);
        let (_, adb_status) = mistel_runtime::studio::resolve_studio_adb_status(
            self.settings.adb_path.as_deref(),
            Some(&managed_adb),
        );
        self.adb_path = adb_status.path.clone();
        self.devices_ui.adb_status = adb_status;

        let keys = settings::app_keys(&self.paths.config_dir);
        self.keychain = settings::keychain_state(&mistel_core::keystore::Keychain::new());
        self.settings_ui.key_rows = settings::key_rows(&keys, self.keychain.ok).unwrap_or_default();
        self.key_count = self.settings_ui.key_rows.len();
        if self.active_signing_key.as_ref().is_none_or(|kid| {
            !self
                .settings_ui
                .key_rows
                .iter()
                .any(|k| &k.info.key_id == kid && k.info.state != "revoked")
        }) {
            self.active_signing_key = self
                .settings_ui
                .key_rows
                .iter()
                .find(|k| k.info.state != "revoked")
                .map(|k| k.info.key_id.clone());
        }
        self.settings_ui.trust_list =
            settings::trust_keys(&self.paths.config_dir).unwrap_or_default();
    }

    pub fn set_toast(&mut self, kind: Fit, message: impl Into<String>) {
        self.closing_toast = None;
        self.toast_seq = self.toast_seq.wrapping_add(1);
        self.toast = Some(ToastState {
            kind,
            message: message.into(),
            gen: self.toast_seq,
        });
    }

    pub fn dismiss_toast(&mut self) {
        if let Some(t) = self.toast.take() {
            if self.settings.motion != MotionMode::Off {
                self.closing_toast = Some((t, Instant::now()));
            }
        }
    }

    pub fn active_field_mut(&mut self) -> Option<&mut TextField> {
        let id = self.active_input?;
        Some(match id {
            InputId::LibrarySearch => &mut self.library_ui.search,
            InputId::LibraryTargetName => &mut self.library_ui.target_name,
            InputId::LibraryTargetPath => &mut self.library_ui.target_path,
            InputId::PacksFilter => &mut self.packs_ui.filter,
            InputId::EditorSource => {
                let idx = self.editor_ui.active_tab;
                &mut self.editor_ui.tabs.get_mut(idx)?.source
            }
            InputId::EditorFormName => &mut self.editor_ui.form_name,
            InputId::EditorDisasmAddr => &mut self.editor_ui.disasm_addr,
            InputId::ToolsConvertSearch => &mut self.tools_ui.convert_search,
            InputId::ToolsPortBuild => &mut self.tools_ui.port_build,
            InputId::ToolsReleaseVersion => &mut self.tools_ui.release_version,
            InputId::ToolsReleaseChangelog => &mut self.tools_ui.release_changelog,
            InputId::ToolsVerifyPath => &mut self.tools_ui.verify_path,
            InputId::ToolsDiffNew => &mut self.tools_ui.diff_new_path,
            InputId::DevicesAddress => &mut self.devices_ui.address,
            InputId::DevicesPairCode => &mut self.devices_ui.pair_code,
            InputId::DevicesPushTitle => &mut self.devices_ui.push_title,
            InputId::SettingsKeyName => &mut self.settings_ui.key_name,
            InputId::SettingsKeyPass => &mut self.settings_ui.key_pass,
            InputId::SettingsTrustText => &mut self.settings_ui.trust_text,
            InputId::ProjectsDumpDir => &mut self.projects_ui.dump_dir,
            InputId::ProjectsOutDir => &mut self.projects_ui.out_dir,
            InputId::ProjectsTitleId => &mut self.projects_ui.title_id,
            InputId::ProjectsGameName => &mut self.projects_ui.game_name,
            InputId::ProjectsWorkDir => &mut self.projects_ui.work_dir,
            InputId::ProjectsRecipePath => &mut self.projects_ui.recipe_path,
            InputId::ProjectsDisplayAspect => &mut self.projects_ui.display_aspect,
            InputId::ProjectsDisplayLayout => &mut self.projects_ui.display_layout_path,
            InputId::ProjectsFpsLimit => &mut self.projects_ui.fps_limit,
            InputId::ProjectsFpsMax => &mut self.projects_ui.fps_limit_max,
            InputId::ProjectsFpsMin => &mut self.projects_ui.fps_limit_min,
            InputId::ProjectsFpsModes => &mut self.projects_ui.fps_modes,
            InputId::ProjectsOptionsGpu => &mut self.projects_ui.options_gpu,
            InputId::ProjectsOptionsDriver => &mut self.projects_ui.options_driver,
            InputId::ProjectsScreenMinAspect => &mut self.projects_ui.screen_min_aspect,
            InputId::ProjectsScreenMaxAspect => &mut self.projects_ui.screen_max_aspect,
            InputId::ProjectsSmokeArgs => &mut self.projects_ui.smoke_args,
            InputId::ProjectsPackUpdateVersion => &mut self.projects_ui.pack_update_version,
            InputId::ProjectsExportPath => &mut self.projects_ui.export_out_path,
            InputId::ProjectsFileEditor => &mut self.projects_ui.file_editor,
            InputId::ProjectsPatchId => &mut self.projects_ui.patch_id,
            InputId::ProjectsPatchModule => &mut self.projects_ui.patch_module,
            InputId::ProjectsPatchOffset => &mut self.projects_ui.patch_offset,
            InputId::ProjectsPatchBuilds => &mut self.projects_ui.patch_builds,
            InputId::ProjectsPatchExpect => &mut self.projects_ui.patch_expect,
            InputId::ProjectsPatchNote => &mut self.projects_ui.patch_note,
            InputId::ProjectsContentId => &mut self.projects_ui.content_id,
            InputId::ProjectsContentTarget => &mut self.projects_ui.content_target,
            InputId::ProjectsContentKey => &mut self.projects_ui.content_key,
            InputId::ProjectsContentValue => &mut self.projects_ui.content_value,
            InputId::ProjectsCompatDevice => &mut self.projects_ui.lab_compat_device,
            InputId::ProjectsCompatDriver => &mut self.projects_ui.lab_compat_driver,
            InputId::ProjectsCompatFps => &mut self.projects_ui.lab_compat_fps,
            InputId::ProjectsCompatNotes => &mut self.projects_ui.lab_compat_notes,
            InputId::DrawerSearch => &mut self.drawer_search,
        })
    }

    pub fn active_setup_steps(&self) -> &'static [SetupStep] {
        SetupStep::list_for_mode(self.settings.app_mode)
    }

    pub fn current_setup_step(&self) -> SetupStep {
        let steps = self.active_setup_steps();
        steps
            .get(self.setup_step_idx.min(steps.len().saturating_sub(1)))
            .copied()
            .unwrap_or(SetupStep::Welcome)
    }

    pub fn set_setup_step(&mut self, idx: usize) {
        let len = self.active_setup_steps().len();
        let clamped = idx.min(len.saturating_sub(1));
        if clamped != self.setup_step_idx {
            self.setup_step_idx = clamped;
            self.setup_anim_gen = self.setup_anim_gen.wrapping_add(1);
        }
    }

    pub fn persist_settings(&mut self) {
        if let Err(e) = settings::save(&self.paths.config_dir, &self.settings) {
            self.set_toast(Fit::Bad, format!("Could not save settings: {e}"));
        }
    }

    pub fn set_mode(&mut self, mode: AppMode) {
        self.settings.app_mode = mode;
        let max_step = self.active_setup_steps().len().saturating_sub(1);
        if self.setup_step_idx > max_step {
            self.setup_step_idx = max_step;
        }
        let allowed = ScreenId::for_mode(mode);
        if self.screen != ScreenId::Settings && !allowed.contains(&self.screen) {
            self.screen = ScreenId::default_for_mode(mode);
            self.screen_anim_gen = self.screen_anim_gen.wrapping_add(1);
        }
        self.persist_settings();
    }

    pub fn set_theme(&mut self, theme: ThemeMode) {
        self.settings.theme = theme;
        self.persist_settings();
    }

    pub fn set_density(&mut self, density: Density) {
        self.settings.density = density;
        self.persist_settings();
    }

    pub fn set_motion(&mut self, motion: MotionMode) {
        self.settings.motion = motion;
        self.persist_settings();
    }

    pub fn toggle_high_contrast(&mut self) {
        self.settings.high_contrast = !self.settings.high_contrast;
        self.persist_settings();
    }

    pub fn set_workspace_root(&mut self, path: PathBuf) {
        self.settings.workspace_root = Some(path.clone());
        let cheats_dir = path.join("cheats");
        let dumps_dir = path.join("dumps");
        if !self.settings.folders.contains(&cheats_dir) && cheats_dir.is_dir() {
            self.settings.folders.push(cheats_dir);
        }
        if !self.settings.dump_folders.contains(&dumps_dir) && dumps_dir.is_dir() {
            self.settings.dump_folders.push(dumps_dir);
        }
        self.persist_settings();
    }

    pub fn link_engine_folder(&mut self, engine_id: &str, path: PathBuf) {
        let engines_dir = self.paths.data_dir.join("engines");
        let res = recomp_connect_engine(
            &self.paths.config_dir,
            &engines_dir,
            &ConnectEngineOptions {
                engine_id: engine_id.to_string(),
                local_path: Some(path),
                repo_url: None,
                branch: None,
                target_dir: None,
                set_active: true,
                dry_run: false,
            },
            &SystemRecompRunner,
        );
        match res {
            Ok(_) => {
                self.settings.active_engine_id = Some(engine_id.to_string());
                self.persist_settings();
                self.refresh_environment();
                self.set_toast(Fit::Ok, format!("Connected {engine_id} folder."));
            }
            Err(e) => {
                self.set_toast(Fit::Bad, format!("Could not connect engine: {e}"));
            }
        }
    }

    pub fn select_engine(&mut self, engine_id: &str) {
        if !self.engines.iter().any(|e| e.id == engine_id) {
            return;
        }
        self.settings.active_engine_id = Some(engine_id.to_string());
        if let Ok(mut env) = load_recomp_env(&self.paths.config_dir) {
            env.active_engine = Some(engine_id.to_string());
            let _ = mistel_core::recomp::save_recomp_env(&self.paths.config_dir, &env);
        }
        self.persist_settings();
        self.refresh_environment();
    }

    pub fn record_recent_project(&mut self, folder: PathBuf) {
        self.projects_ui.recent_projects.retain(|p| p != &folder);
        self.projects_ui.recent_projects.insert(0, folder);
        self.projects_ui.recent_projects.truncate(10);
        self.settings.recent_projects = self.projects_ui.recent_projects.clone();
        self.persist_settings();
    }

    pub fn reorder_editor_tab(
        &mut self,
        dragged_tab_id: u64,
        target_idx: usize,
        after_mid: Option<bool>,
    ) -> bool {
        let Some(from_idx) = self
            .editor_ui
            .tabs
            .iter()
            .position(|t| t.id == dragged_tab_id)
        else {
            return false;
        };
        if target_idx >= self.editor_ui.tabs.len() || from_idx == target_idx {
            return false;
        }
        if let Some(after) = after_mid {
            if (from_idx < target_idx && !after) || (from_idx > target_idx && after) {
                return false;
            }
        }
        let active_id = self
            .editor_ui
            .tabs
            .get(self.editor_ui.active_tab)
            .map(|t| t.id);
        let tab = self.editor_ui.tabs.remove(from_idx);
        let insert_at = target_idx.min(self.editor_ui.tabs.len());
        self.editor_ui.tabs.insert(insert_at, tab);
        if let Some(aid) = active_id {
            if let Some(new_active) = self.editor_ui.tabs.iter().position(|t| t.id == aid) {
                self.editor_ui.active_tab = new_active;
            }
        }
        true
    }

    pub fn move_editor_tab_to_end(&mut self, dragged_tab_id: u64) -> bool {
        let len = self.editor_ui.tabs.len();
        if len < 2 {
            return false;
        }
        self.reorder_editor_tab(dragged_tab_id, len - 1, None)
    }

    pub fn set_update_channel(&mut self, channel: UpdateChannel) {
        self.settings.update_channel = channel;
        self.persist_settings();
    }

    pub fn set_update_schedule(&mut self, schedule: UpdateSchedule) {
        self.settings.update_schedule = schedule;
        self.persist_settings();
    }

    pub fn go_screen(&mut self, screen: ScreenId) {
        self.active_input = None;
        if self.screen != screen {
            self.screen = screen;
            self.screen_anim_gen = self.screen_anim_gen.wrapping_add(1);
        }
    }

    pub fn sync_open_tabs_session(&self) {
        let paths: Vec<PathBuf> = self
            .editor_ui
            .tabs
            .iter()
            .filter_map(|t| t.path.clone())
            .collect();
        mistel_runtime::instance::save_open_tabs(&self.paths.data_dir, &paths);
    }

    pub fn open_file_in_editor(&mut self, path: PathBuf) {
        if let Some(pos) = self
            .editor_ui
            .tabs
            .iter()
            .position(|t| t.path.as_ref() == Some(&path))
        {
            self.editor_ui.active_tab = pos;
            self.set_mode(AppMode::Studio);
            self.go_screen(ScreenId::Editor);
            return;
        }
        match editor::read_text(&path) {
            Ok(ft) => {
                let parsed = Some(editor::parse(&ft.text));
                let title = path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("cheat.mncf")
                    .to_string();
                self.editor_ui.tabs.push(EditorTab {
                    id: next_editor_tab_id(),
                    path: Some(path),
                    title,
                    dirty: false,
                    source: TextField::new("Write .mncf source...")
                        .multiline()
                        .with_value(ft.text),
                    source_vscroll: gpui::ScrollHandle::new(),
                    source_hscroll: gpui::ScrollHandle::new(),
                    parsed,
                    selected_cheat: 0,
                    check: None,
                });
                self.editor_ui.active_tab = self.editor_ui.tabs.len() - 1;
                self.editor_ui.last_error = None;
                self.sync_open_tabs_session();
                self.set_mode(AppMode::Studio);
                self.go_screen(ScreenId::Editor);
            }
            Err(e) => self.set_toast(Fit::Bad, format!("Open editor failed: {e}")),
        }
    }

    /// Opens an external path supplied via CLI args, OS file association, or single-instance IPC.
    pub fn open_external_path(&mut self, path: PathBuf) -> bool {
        if path.is_dir() && path.join("mistel.toml").is_file() {
            let cfg_dir = self.paths.config_dir.clone();
            match mistel_runtime::studio::open_project_with_links(&path, &cfg_dir) {
                Ok(info) => {
                    self.record_recent_project(path);
                    self.push_activity(Fit::Ok, "project", format!("Opened {}", info.name));
                    self.projects_ui.project = Some(info);
                    self.projects_ui.file_snapshot.clear();
                    self.projects_ui.release_studio_open = false;
                    self.reload_project_tree_now();
                    self.set_mode(AppMode::Studio);
                    self.go_screen(ScreenId::Projects);
                    return true;
                }
                Err(e) => {
                    self.set_toast(Fit::Bad, format!("Could not open project: {e}"));
                    return false;
                }
            }
        }
        if !path.is_file() {
            return false;
        }
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase();
        match ext.as_str() {
            "mncf" => {
                self.open_file_in_editor(path);
                true
            }
            "mncp" => {
                if let Some(idx) = self.library_ui.index.as_ref() {
                    if let Some(pos) = idx.packs.iter().position(|p| p.path == path) {
                        self.packs_ui.selected_pack_idx = Some(pos);
                    }
                }
                self.set_toast(
                    Fit::Ok,
                    format!(
                        "Opened pack {}",
                        path.file_name()
                            .map(|n| n.to_string_lossy().into_owned())
                            .unwrap_or_else(|| path.display().to_string())
                    ),
                );
                self.go_screen(if self.settings.app_mode == AppMode::Player {
                    ScreenId::Packs
                } else {
                    ScreenId::Library
                });
                true
            }
            "pnk" => {
                self.tools_ui
                    .verify_path
                    .set_value(path.display().to_string());
                self.tools_ui.tab = ToolsTab::Verify;
                self.set_mode(AppMode::Studio);
                self.go_screen(ScreenId::Tools);
                self.set_toast(
                    Fit::Ok,
                    format!(
                        "Loaded kit {} for verification.",
                        path.file_name()
                            .map(|n| n.to_string_lossy().into_owned())
                            .unwrap_or_else(|| path.display().to_string())
                    ),
                );
                true
            }
            _ => false,
        }
    }

    pub fn finish_setup(&mut self) {
        self.settings.setup_completed = true;
        self.screen = ScreenId::default_for_mode(self.settings.app_mode);
        self.active_input = None;
        self.persist_settings();
        if self.settings.motion == MotionMode::Off {
            self.stage = AppStage::Shell;
        } else {
            self.stage = AppStage::MorphToShell {
                started_at: Instant::now(),
            };
        }
    }

    pub fn reopen_setup(&mut self) {
        self.setup_step_idx = 0;
        self.setup_anim_gen = self.setup_anim_gen.wrapping_add(1);
        self.palette_open = false;
        self.active_input = None;
        if self.settings.motion == MotionMode::Off {
            self.stage = AppStage::Setup;
        } else {
            self.stage = AppStage::MorphToSetup {
                started_at: Instant::now(),
            };
        }
    }

    pub fn active_engine(&self) -> Option<&EngineEntry> {
        let preferred = self.settings.active_engine_id.as_deref();
        preferred
            .and_then(|id| self.engines.iter().find(|e| e.id == id))
            .or_else(|| self.engines.iter().find(|e| e.active))
            .or_else(|| self.engines.first())
    }

    pub fn update_endpoint(&self) -> &'static str {
        updater::endpoint_for_channel(self.settings.update_channel)
    }

    pub fn update_pubkey(&self) -> Option<&'static str> {
        Some(DEFAULT_UPDATE_PUBKEY)
    }

    pub fn push_activity(&mut self, level: Fit, source: &str, message: impl Into<String>) {
        self.activity_log.push(ActivityEntry {
            at: utc_clock_hms(),
            level,
            source: source.to_string(),
            message: message.into(),
        });
        if self.activity_log.len() > 300 {
            let drain = self.activity_log.len() - 300;
            self.activity_log.drain(0..drain);
        }
    }

    pub fn open_dialog(&mut self, dlg: AppDialog) {
        self.dialog_seq = self.dialog_seq.wrapping_add(1);
        self.closing_dialog = None;
        self.close_popover();
        self.active_dialog = Some(dlg);
    }

    pub fn close_dialog(&mut self) {
        if let Some(dlg) = self.active_dialog.take() {
            if self.settings.motion != MotionMode::Off {
                self.closing_dialog = Some((dlg, Instant::now()));
            }
        }
        self.active_input = None;
    }

    pub fn toggle_popover(&mut self, pop: StatusPopover) {
        if self.status_popover == Some(pop) {
            self.close_popover();
        } else {
            self.closing_popover = None;
            self.popover_seq = self.popover_seq.wrapping_add(1);
            self.status_popover = Some(pop);
        }
    }

    pub fn close_popover(&mut self) {
        if let Some(pop) = self.status_popover.take() {
            if self.settings.motion != MotionMode::Off {
                self.closing_popover = Some((pop, Instant::now()));
            }
        }
    }

    pub fn reset_caret_blink(&mut self) {
        self.caret_last_activity = Instant::now();
    }

    pub fn caret_visible(&self) -> bool {
        if self.active_input.is_none() && !self.palette_open {
            return false;
        }
        (self.caret_last_activity.elapsed().as_millis() / 530).is_multiple_of(2)
    }

    pub fn open_palette(&mut self) {
        self.closing_palette = None;
        self.palette_open = true;
        self.palette_query.clear();
        self.palette_selected = 0;
        self.active_input = None;
        self.reset_caret_blink();
        self.close_popover();
    }

    pub fn palette_entries(&self) -> Vec<PaletteEntry> {
        use crate::icons::Icon;

        let mut candidates: Vec<(PaletteEntry, Option<String>)> = Vec::new();
        let querying = !self.palette_query.trim().is_empty();

        if self.projects_ui.project.is_some() {
            let mut file_count = 0usize;
            for node in &self.projects_ui.tree_files {
                if node.is_dir {
                    continue;
                }
                if !querying && file_count >= 6 {
                    break;
                }
                file_count += 1;
                candidates.push((
                    PaletteEntry {
                        group: PaletteGroup::ProjectFiles,
                        label: node.rel_path.clone(),
                        subtitle: None,
                        icon: Icon::File,
                        shortcut: None,
                        target: PaletteTarget::ProjectFile(node.rel_path.clone()),
                        match_indices: Vec::new(),
                    },
                    None,
                ));
            }
        }

        for (i, tab) in self.editor_ui.tabs.iter().enumerate() {
            let sub = tab
                .path
                .as_ref()
                .and_then(|p| p.file_name())
                .map(|n| n.to_string_lossy().into_owned());
            candidates.push((
                PaletteEntry {
                    group: PaletteGroup::OpenTabs,
                    label: tab.title.clone(),
                    subtitle: sub,
                    icon: Icon::Editor,
                    shortcut: None,
                    target: PaletteTarget::EditorTab(i),
                    match_indices: Vec::new(),
                },
                None,
            ));
        }

        if querying {
            if let Some(idx) = &self.library_ui.index {
                for (i, f) in idx.files.iter().enumerate() {
                    let fname = f
                        .path
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_else(|| f.path.display().to_string());
                    let gname = idx
                        .games
                        .iter()
                        .find(|g| g.game_id == f.game_id)
                        .and_then(|g| g.name.as_deref())
                        .or(f.game_name.as_deref());
                    let (label, subtitle) = match gname {
                        Some(name) if !name.trim().is_empty() => {
                            let sub = if f.game_id.is_empty() {
                                fname.clone()
                            } else {
                                format!("{} | {fname}", f.game_id)
                            };
                            (name.to_string(), Some(sub))
                        }
                        _ => (
                            fname.clone(),
                            (!f.game_id.is_empty()).then(|| f.game_id.clone()),
                        ),
                    };
                    let extra = format!("{} {}", f.game_id, f.path.display());
                    candidates.push((
                        PaletteEntry {
                            group: PaletteGroup::Library,
                            label,
                            subtitle,
                            icon: Icon::Library,
                            shortcut: None,
                            target: PaletteTarget::LibraryFile(i),
                            match_indices: Vec::new(),
                        },
                        Some(extra),
                    ));
                }
            }
        }

        let screens = [
            (ScreenId::Projects, Icon::Projects),
            (ScreenId::Library, Icon::Library),
            (ScreenId::Packs, Icon::Packs),
            (ScreenId::Editor, Icon::Editor),
            (ScreenId::Tools, Icon::Tools),
            (ScreenId::Devices, Icon::Devices),
            (ScreenId::Settings, Icon::Settings),
        ];
        for (scr, ic) in screens {
            candidates.push((
                PaletteEntry {
                    group: PaletteGroup::Screens,
                    label: scr.label().to_string(),
                    subtitle: None,
                    icon: ic,
                    shortcut: None,
                    target: PaletteTarget::Screen(scr),
                    match_indices: Vec::new(),
                },
                None,
            ));
        }

        let mut cmds = vec![
            (
                "toggle-console",
                "Toggle diagnostic console",
                Some("Ctrl J"),
            ),
            ("toggle-sidebar", "Toggle sidebar", Some("Ctrl B")),
        ];
        if self.projects_ui.project.is_some() {
            cmds.push(("open-release-studio", "Open Release Studio", None));
        }
        cmds.extend_from_slice(&[
            ("scan-library", "Scan library folders", None),
            ("mode-toggle", "Switch Player / Studio mode", None),
            (
                "theme-toggle",
                "Toggle Light (Paper) / Dark (Deep Olive)",
                None,
            ),
            ("check-updates", "Check for Mistel updates", None),
            ("rerun-setup", "Run setup assistant again", None),
        ]);
        for (cid, label, shortcut) in cmds {
            candidates.push((
                PaletteEntry {
                    group: PaletteGroup::Commands,
                    label: label.to_string(),
                    subtitle: None,
                    icon: Icon::Terminal,
                    shortcut,
                    target: PaletteTarget::Command(cid),
                    match_indices: Vec::new(),
                },
                None,
            ));
        }

        if !querying {
            return candidates.into_iter().map(|(e, _)| e).collect();
        }

        let q = self.palette_query.trim();
        let mut ranked: Vec<(PaletteEntry, i32)> = Vec::new();
        for (mut entry, extra) in candidates {
            if let Some((score, hits)) = fuzzy_match(q, &entry.label) {
                entry.match_indices = hits;
                ranked.push((entry, score));
            } else if let Some(sub) = entry.subtitle.as_deref() {
                if let Some((score, _)) = fuzzy_match(q, sub) {
                    ranked.push((entry, score - 80));
                }
            } else if let Some(ext) = extra.as_deref() {
                if let Some((score, _)) = fuzzy_match(q, ext) {
                    ranked.push((entry, score - 120));
                }
            }
        }

        ranked.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.label.cmp(&b.0.label)));
        ranked.truncate(50);

        let mut group_order: Vec<PaletteGroup> = Vec::new();
        for (entry, _) in &ranked {
            if !group_order.contains(&entry.group) {
                group_order.push(entry.group);
            }
        }
        ranked.sort_by_key(|(entry, _)| {
            group_order
                .iter()
                .position(|g| *g == entry.group)
                .unwrap_or(usize::MAX)
        });
        ranked.into_iter().map(|(e, _)| e).collect()
    }

    pub fn close_palette(&mut self) {
        if self.palette_open {
            self.palette_open = false;
            self.palette_query.clear();
            if self.settings.motion != MotionMode::Off {
                self.closing_palette = Some(Instant::now());
            }
        }
    }

    pub fn toggle_drawer(&mut self) {
        if self.drawer_open {
            self.drawer_open = false;
            if self.settings.motion != MotionMode::Off {
                self.closing_drawer = Some(Instant::now());
            }
        } else {
            self.closing_drawer = None;
            self.drawer_open = true;
        }
    }

    pub fn apply_project_snapshot(
        &mut self,
        mut nodes: Vec<ProjectFileNode>,
        new_map: BTreeMap<String, (u64, u64)>,
        seed_only: bool,
    ) {
        let now_str = utc_clock_hms();
        let mut changed_paths = HashSet::new();
        if !seed_only {
            for (path, meta) in &new_map {
                match self.projects_ui.file_snapshot.get(path) {
                    None => {
                        changed_paths.insert(path.clone());
                        self.live_changes.push(FileChangeEvent {
                            rel_path: path.clone(),
                            kind: "created",
                            at: now_str.clone(),
                        });
                        self.push_activity(Fit::Ok, "watch", format!("Created {path}"));
                    }
                    Some(prev) if prev != meta => {
                        changed_paths.insert(path.clone());
                        self.live_changes.push(FileChangeEvent {
                            rel_path: path.clone(),
                            kind: "modified",
                            at: now_str.clone(),
                        });
                        self.push_activity(Fit::Ok, "watch", format!("Modified {path}"));
                    }
                    _ => {}
                }
            }
            let removed: Vec<String> = self
                .projects_ui
                .file_snapshot
                .keys()
                .filter(|old_path| !new_map.contains_key(*old_path))
                .cloned()
                .collect();
            for old_path in removed {
                self.live_changes.push(FileChangeEvent {
                    rel_path: old_path.clone(),
                    kind: "deleted",
                    at: now_str.clone(),
                });
                self.push_activity(Fit::Warn, "watch", format!("Removed {old_path}"));
            }
            if self.live_changes.len() > 200 {
                let drain = self.live_changes.len() - 200;
                self.live_changes.drain(0..drain);
            }
        }
        for node in &mut nodes {
            if changed_paths.contains(&node.rel_path) {
                node.modified_recently = true;
            }
        }
        if let (Some(open_rel), Some(proj)) = (
            self.projects_ui.open_file.as_ref(),
            self.projects_ui.project.as_ref(),
        ) {
            if changed_paths.contains(open_rel) || (seed_only && !self.projects_ui.file_dirty) {
                let full = Path::new(&proj.project_dir).join(open_rel);
                if let Ok(raw) = std::fs::read(&full) {
                    if !raw.contains(&0) {
                        if let Ok(txt) = std::str::from_utf8(&raw) {
                            let norm = txt.replace("\r\n", "\n");
                            self.projects_ui.file_preview = norm.clone();
                            if self.projects_ui.file_dirty {
                                self.projects_ui.file_external_conflict = true;
                            } else {
                                self.projects_ui.file_editor.set_value(norm);
                                self.projects_ui.file_external_conflict = false;
                            }
                        }
                    }
                }
            }
        }
        self.projects_ui.tree_files = nodes;
        self.projects_ui.file_snapshot = new_map;
    }

    pub fn reload_project_tree_now(&mut self) {
        let Some(proj) = self.projects_ui.project.as_ref() else {
            return;
        };
        let dir = PathBuf::from(&proj.project_dir);
        let (nodes, map) = collect_project_snapshot(&dir);
        if self.projects_ui.open_file.is_none() {
            if let Some(first_file) = nodes.iter().find(|n| !n.is_dir) {
                self.projects_ui.open_file = Some(first_file.rel_path.clone());
            }
        }
        self.apply_project_snapshot(nodes, map, true);
    }
}

pub fn utc_clock_hms() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let day = secs % 86_400;
    let h = day / 3600;
    let m = (day % 3600) / 60;
    let s = day % 60;
    format!("{h:02}:{m:02}:{s:02}")
}

pub fn collect_project_snapshot(
    root: &Path,
) -> (Vec<ProjectFileNode>, BTreeMap<String, (u64, u64)>) {
    let mut nodes = Vec::new();
    let mut map = BTreeMap::new();
    walk_snapshot_dir(root, root, 0, &mut nodes, &mut map);
    (nodes, map)
}

fn walk_snapshot_dir(
    root: &Path,
    dir: &Path,
    depth: usize,
    nodes: &mut Vec<ProjectFileNode>,
    map: &mut BTreeMap<String, (u64, u64)>,
) {
    if depth > 4 || nodes.len() > 300 {
        return;
    }
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<_> = rd.flatten().collect();
    entries.sort_by_key(|e| {
        let is_dir = e.file_type().map(|t| t.is_dir()).unwrap_or(false);
        (!is_dir, e.file_name())
    });

    for entry in entries {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') || matches!(name.as_str(), "target" | "node_modules" | "build") {
            continue;
        }
        let path = entry.path();
        let rel = path
            .strip_prefix(root)
            .unwrap_or(&path)
            .to_string_lossy()
            .replace('\\', "/");
        let is_dir = entry.file_type().map(|t| t.is_dir()).unwrap_or(false);
        let (size_bytes, mtime_secs) = entry
            .metadata()
            .map(|m| {
                let mt = m
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                    .map(|d| d.as_secs())
                    .unwrap_or(0);
                (m.len(), mt)
            })
            .unwrap_or((0, 0));
        if !is_dir {
            map.insert(rel.clone(), (mtime_secs, size_bytes));
        }
        nodes.push(ProjectFileNode {
            rel_path: rel,
            name,
            is_dir,
            depth,
            size_bytes,
            modified_recently: false,
        });
        if is_dir {
            walk_snapshot_dir(root, &path, depth + 1, nodes, map);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_fonts() -> FontSet {
        FontSet {
            sans: "Segoe UI".into(),
            mono: "Cascadia Mono".into(),
            bundled_sans_loaded: false,
            bundled_mono_loaded: false,
        }
    }

    #[test]
    fn setup_steps_adapt_between_player_and_studio_modes() {
        assert_eq!(SetupStep::list_for_mode(AppMode::Player).len(), 3);
        assert_eq!(SetupStep::list_for_mode(AppMode::Studio).len(), 4);
        assert!(!SetupStep::list_for_mode(AppMode::Player).contains(&SetupStep::Engines));
        assert!(SetupStep::list_for_mode(AppMode::Studio).contains(&SetupStep::Engines));
    }

    #[test]
    fn morph_state_respects_motion_off_and_clamps_steps_on_mode_switch() {
        let root = std::env::temp_dir().join(format!("mistel-app-state-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let paths = AppPaths::from_root(&root);
        let mut st = MistelState::load(paths, test_fonts());
        assert_eq!(st.stage, AppStage::Setup);
        st.set_setup_step(3);
        assert_eq!(st.current_setup_step(), SetupStep::Ready);

        st.set_mode(AppMode::Player);
        assert_eq!(st.setup_step_idx, 2);
        assert_eq!(st.current_setup_step(), SetupStep::Ready);

        st.set_motion(MotionMode::Off);
        st.finish_setup();
        assert_eq!(st.stage, AppStage::Shell);
        assert!(st.settings.setup_completed);

        st.reopen_setup();
        assert_eq!(st.stage, AppStage::Setup);
        assert_eq!(st.setup_step_idx, 0);

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn palette_filter_matches_label_and_category() {
        assert_eq!(filter_palette_actions("").len(), palette_actions().len());
        let hits = filter_palette_actions("olive");
        assert!(hits.iter().any(|a| a.id == "theme-toggle"));
        assert!(filter_palette_actions("zzzz-missing").is_empty());
    }

    #[test]
    fn fuzzy_match_and_palette_entries_group_cleanly() {
        let (pref_score, pref_hits) = fuzzy_match("proj", "Projects").unwrap();
        assert_eq!(pref_hits, vec![0, 1, 2, 3]);
        let (sub_score, sub_hits) = fuzzy_match("pjs", "Projects").unwrap();
        assert_eq!(sub_hits, vec![0, 3, 7]);
        assert!(pref_score > sub_score);
        assert!(fuzzy_match("xyz", "Projects").is_none());

        let root = std::env::temp_dir().join(format!("mistel-pal-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let mut st = MistelState::load(AppPaths::from_root(&root), test_fonts());
        assert!(!st.palette_entries().is_empty());
        st.palette_query = "console".to_string();
        let hits = st.palette_entries();
        assert_eq!(hits[0].group, PaletteGroup::Commands);
        assert!(hits[0].label.contains("console"));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn untitled_editor_tab_parses_cleanly_without_errors() {
        let tab = EditorTab::new_untitled();
        let parsed = tab.parsed.expect("initial tab should be parsed");
        assert!(
            parsed.error.is_none(),
            "unexpected parse error: {:?}",
            parsed.error
        );
        let model = parsed.model.expect("initial tab should produce a model");
        assert_eq!(model.cheats.len(), 1);
        assert_eq!(model.cheats[0].name, "Example Cheat");
    }

    #[test]
    fn reorder_editor_tab_moves_preserves_active_and_respects_midpoint() {
        let root = std::env::temp_dir().join(format!("mistel-tab-reorder-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let mut st = MistelState::load(AppPaths::from_root(&root), test_fonts());
        st.editor_ui.tabs.push(EditorTab::new_untitled());
        st.editor_ui.tabs.push(EditorTab::new_untitled());
        let id0 = st.editor_ui.tabs[0].id;
        let id1 = st.editor_ui.tabs[1].id;
        let id2 = st.editor_ui.tabs[2].id;
        st.editor_ui.active_tab = 0;

        // Midpoint guard rejects premature move
        assert!(!st.reorder_editor_tab(id0, 1, Some(false)));
        // Past midpoint swaps 0 -> 1 and tracks active_tab on id0
        assert!(st.reorder_editor_tab(id0, 1, Some(true)));
        assert_eq!(
            st.editor_ui.tabs.iter().map(|t| t.id).collect::<Vec<_>>(),
            vec![id1, id0, id2]
        );
        assert_eq!(st.editor_ui.active_tab, 1);

        // Move active id0 to end via drop zone
        assert!(st.move_editor_tab_to_end(id0));
        assert_eq!(
            st.editor_ui.tabs.iter().map(|t| t.id).collect::<Vec<_>>(),
            vec![id1, id2, id0]
        );
        assert_eq!(st.editor_ui.active_tab, 2);

        // Dragging right-to-left past midpoint moves id0 -> 0
        assert!(!st.reorder_editor_tab(id0, 0, Some(true)));
        assert!(st.reorder_editor_tab(id0, 0, Some(false)));
        assert_eq!(
            st.editor_ui.tabs.iter().map(|t| t.id).collect::<Vec<_>>(),
            vec![id0, id1, id2]
        );
        assert_eq!(st.editor_ui.active_tab, 0);

        let _ = std::fs::remove_dir_all(&root);
    }
}
