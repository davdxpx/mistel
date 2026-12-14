//! Application state, navigation routes, setup step machine, morph transition, and command
//! palette filtering.

use std::path::PathBuf;
use std::time::Instant;

use mistel_core::recomp::{
    load_recomp_env, recomp_connect_engine, ConnectEngineOptions, SystemRecompRunner,
};
use mistel_runtime::device::find_adb;
use mistel_runtime::device::install::managed_dir;
use mistel_runtime::engines::{list_engines, EngineEntry};
use mistel_runtime::settings::{
    self, AppMode, DarkLeafStyle, Density, KeychainState, MotionMode, Settings, ThemeMode,
    UpdateChannel, UpdateSchedule,
};
use mistel_runtime::toolchain::{inspect_status, ToolchainStatus};
use mistel_runtime::updater::{self, UpdateCheckResult, DEFAULT_UPDATE_PUBKEY};
use mistel_runtime::AppPaths;

use crate::assets::FontSet;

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
    Devices,
    Tools,
    Settings,
}

impl ScreenId {
    pub fn label(self) -> &'static str {
        match self {
            ScreenId::Projects => "Projects",
            ScreenId::Library => "Library",
            ScreenId::Packs => "Packs & Kits",
            ScreenId::Devices => "Devices",
            ScreenId::Tools => "Tools",
            ScreenId::Settings => "Settings",
        }
    }

    pub fn for_mode(mode: AppMode) -> &'static [ScreenId] {
        match mode {
            AppMode::Player => &[ScreenId::Library, ScreenId::Packs, ScreenId::Devices],
            AppMode::Studio => &[ScreenId::Projects, ScreenId::Library, ScreenId::Tools],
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
                "Mistel separates the workbench from each target runtime. Connect a local engine checkout or set up isolated tools later."
            }
            (SetupStep::Ready, _) => {
                "Your folders, theme, and local checks are in place. Launch Mistel or jump back to adjust any step."
            }
        }
    }
}

/// Command action surfaced in the `Ctrl+K` palette.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PaletteAction {
    pub id: &'static str,
    pub label: &'static str,
    pub category: &'static str,
    pub shortcut: Option<&'static str>,
}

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
            id: "go-devices",
            label: "Go to Devices",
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
            id: "go-settings",
            label: "Open Settings",
            category: "Navigate",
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
            label: "Toggle Light (Paper) / Dark (Olive-Charcoal)",
            category: "Look",
            shortcut: None,
        },
        PaletteAction {
            id: "dark-leaf-toggle",
            label: "Toggle Dark Sidebar Leaf (Muted Leaf / Deep Olive)",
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
    pub status_notice: Option<String>,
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
            settings_section: SettingsSection::Appearance,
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
            status_notice: None,
        };
        st.refresh_environment();
        st
    }

    pub fn refresh_environment(&mut self) {
        self.engines = list_engines(&self.paths.config_dir);
        self.toolchain = inspect_status(&self.paths.config_dir, &self.paths.data_dir);
        let managed_adb = managed_dir(&self.paths.data_dir);
        self.adb_path = find_adb(None, Some(&managed_adb))
            .ok()
            .map(|p| p.display().to_string());
        let keys = settings::app_keys(&self.paths.config_dir);
        self.keychain = settings::keychain_state(&mistel_core::keystore::Keychain::new());
        self.key_count = keys.list().map(|v| v.len()).unwrap_or(0);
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
            self.status_notice = Some(format!("Could not save settings: {e}"));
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

    pub fn set_dark_leaf_style(&mut self, style: DarkLeafStyle) {
        self.settings.dark_leaf_style = style;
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
                self.status_notice = Some(format!("Connected {engine_id} folder."));
            }
            Err(e) => {
                self.status_notice = Some(format!("Could not connect engine: {e}"));
            }
        }
    }

    pub fn select_engine(&mut self, engine_id: &str) {
        self.settings.active_engine_id = Some(engine_id.to_string());
        if let Ok(mut env) = load_recomp_env(&self.paths.config_dir) {
            env.active_engine = Some(engine_id.to_string());
            let _ = mistel_core::recomp::save_recomp_env(&self.paths.config_dir, &env);
        }
        self.persist_settings();
        self.refresh_environment();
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
        if self.screen != screen {
            self.screen = screen;
            self.screen_anim_gen = self.screen_anim_gen.wrapping_add(1);
        }
    }

    pub fn finish_setup(&mut self) {
        self.settings.setup_completed = true;
        self.screen = ScreenId::default_for_mode(self.settings.app_mode);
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
        let root = std::env::temp_dir().join(format!("mistel-native-state-{}", std::process::id()));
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
        assert!(hits.iter().any(|a| a.id == "dark-leaf-toggle"));
        assert!(filter_palette_actions("zzzz-missing").is_empty());
    }
}
