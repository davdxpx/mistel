//! Root GPUI application entity: window chrome, morph animation driver, background task
//! launchers, keyboard routing, and dispatch between Setup and the Mistel Shell.

use gpui::{
    div, prelude::*, px, App, Context, Div, FocusHandle, KeyDownEvent, Window, WindowControlArea,
};
use mistel_runtime::device::install as adb_install;
use mistel_runtime::library::{self, Config as LibConfig};
use mistel_runtime::settings::AppMode;
use mistel_runtime::toolchain;
use mistel_runtime::updater::{self, UpdateCheckResult};
use mistel_runtime::AppPaths;

use crate::assets::FontSet;
use crate::components::{icon_segment, state_badge, toast_banner, Fit};
use crate::icons::{icon, mistel_mark, Icon};
use crate::motion;
use crate::setup::SegmentExt;
use crate::state::{filter_palette_actions, AppStage, MistelState, ScreenId, SettingsSection};
use crate::theme::{DensityMetrics, Palette};

pub struct MistelApp {
    pub state: MistelState,
    pub focus_handle: FocusHandle,
}

impl MistelApp {
    pub fn new(paths: AppPaths, fonts: FontSet, cx: &mut Context<Self>) -> Self {
        let mut state = MistelState::load(paths, fonts);
        if matches!(state.stage, AppStage::Shell) {
            // Populate library counts on startup when already set up.
            let cfg = LibConfig {
                folders: state.settings.folders.clone(),
                dump_folders: state.settings.dump_folders.clone(),
                targets: state.settings.targets.clone(),
            };
            if !cfg.folders.is_empty() {
                let runs = state.library_runs.clone();
                if let Ok(idx) = library::scan(&runs, &cfg, &|_, _| {}) {
                    state.library_ui.index = Some(idx);
                }
            }
        }
        let focus_handle = cx.focus_handle();
        let _ = cx;
        Self {
            state,
            focus_handle,
        }
    }

    pub fn palette(&self, window: &Window) -> Palette {
        Palette::resolve(&self.state.settings, window.appearance())
    }

    pub fn density(&self) -> DensityMetrics {
        DensityMetrics::from_density(self.state.settings.density)
    }

    pub fn trigger_library_scan(&mut self, cx: &mut Context<Self>) {
        if self.state.library_ui.scanning {
            return;
        }
        self.state.library_ui.scanning = true;
        self.state.library_ui.scan_error = None;
        self.state.library_ui.scan_progress = (0, 0);
        cx.notify();

        let runs = self.state.library_runs.clone();
        let cfg = LibConfig {
            folders: self.state.settings.folders.clone(),
            dump_folders: self.state.settings.dump_folders.clone(),
            targets: self.state.settings.targets.clone(),
        };

        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { library::scan(&runs, &cfg, &|_, _| {}) })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.state.library_ui.scanning = false;
                match res {
                    Ok(idx) => {
                        let count = idx.files.len() + idx.packs.len();
                        app.state.library_ui.index = Some(idx);
                        app.state.library_ui.scan_error = None;
                        if count > 0 && app.state.library_ui.selected_idx.is_none() {
                            app.state.library_ui.selected_idx = Some(0);
                        }
                        app.state
                            .set_toast(Fit::Ok, format!("Scanned {count} entries in library."));
                    }
                    Err(e) => {
                        let msg = e.to_string();
                        app.state.library_ui.scan_error = Some(msg.clone());
                        app.state.set_toast(Fit::Bad, format!("Scan failed: {msg}"));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn trigger_toolchain_install(&mut self, cx: &mut Context<Self>) {
        if self.state.settings_ui.toolchain_installing {
            return;
        }
        let ctrl = self.state.toolchain_ctrl.clone();
        let Ok((guard, cancel)) = ctrl.begin() else {
            self.state
                .set_toast(Fit::Warn, "Toolchain installation already in progress.");
            return;
        };
        drop(guard);

        self.state.settings_ui.toolchain_installing = true;
        self.state.settings_ui.toolchain_stage = Some("Starting...".to_string());
        self.state.settings_ui.toolchain_log.clear();
        cx.notify();

        let cfg_dir = self.state.paths.config_dir.clone();
        let data_dir = self.state.paths.data_dir.clone();
        let engine_id = self.state.active_engine().map(|e| e.id.clone());

        cx.spawn(async move |this, cx| {
            let (tx, rx) = std::sync::mpsc::channel::<toolchain::ToolchainProgress>();
            let handle = cx.background_executor().spawn(async move {
                toolchain::run_install_toolchain_blocking(
                    cfg_dir,
                    data_dir,
                    engine_id,
                    cancel,
                    std::sync::Arc::new(move |prog| {
                        let _ = tx.send(prog);
                    }),
                )
            });

            let mut disconnected = false;
            loop {
                loop {
                    match rx.try_recv() {
                        Ok(prog) => {
                            let _ = this.update(cx, |app, cx| {
                                app.state.settings_ui.toolchain_stage = Some(prog.message.clone());
                                app.state.settings_ui.toolchain_log.push(prog.message);
                                if let Some(total) = prog.total_bytes {
                                    app.state.settings_ui.toolchain_progress =
                                        (prog.done_bytes, total);
                                }
                                cx.notify();
                            });
                        }
                        Err(std::sync::mpsc::TryRecvError::Empty) => break,
                        Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                            disconnected = true;
                            break;
                        }
                    }
                }
                if disconnected {
                    break;
                }
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(80))
                    .await;
            }

            let res = handle.await;
            let _ = this.update(cx, |app, cx| {
                app.state.settings_ui.toolchain_installing = false;
                app.state.settings_ui.toolchain_stage = None;
                app.state.refresh_environment();
                match res {
                    Ok(done) => {
                        let msg = if done.warnings.is_empty() {
                            "Managed toolchain verified and ready.".to_string()
                        } else {
                            format!(
                                "Toolchain ready ({} warning(s): {})",
                                done.warnings.len(),
                                done.warnings[0]
                            )
                        };
                        app.state.set_toast(Fit::Ok, msg);
                    }
                    Err(e) => {
                        app.state.settings_ui.toolchain_log.push(e.clone());
                        app.state
                            .set_toast(Fit::Bad, format!("Toolchain setup failed: {e}"));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn trigger_adb_install(&mut self, cx: &mut Context<Self>) {
        if self.state.devices_ui.installing_adb {
            return;
        }
        self.state.devices_ui.installing_adb = true;
        self.state.devices_ui.last_error = None;
        cx.notify();

        let data_dir = self.state.paths.data_dir.clone();
        let ctrl = self.state.adb_install_ctrl.clone();
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move {
                    let Ok((_guard, cancel)) = ctrl.begin() else {
                        return Err("Platform tools installation already running".to_string());
                    };
                    adb_install::install_platform_tools_blocking(&data_dir, &cancel, |_| {})
                })
                .await;

            let _ = this.update(cx, |app, cx| {
                app.state.devices_ui.installing_adb = false;
                app.state.refresh_environment();
                match res {
                    Ok(ok) => {
                        let ver = ok.version.unwrap_or_else(|| "installed".to_string());
                        app.state.set_toast(Fit::Ok, format!("ADB ready ({ver})"));
                    }
                    Err(e) => {
                        app.state.devices_ui.last_error = Some(e.clone());
                        app.state
                            .set_toast(Fit::Bad, format!("ADB install failed: {e}"));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn trigger_update_check(&mut self, cx: &mut Context<Self>) {
        if self.state.update_checking {
            return;
        }
        self.state.update_checking = true;
        self.state.update_error = None;
        cx.notify();

        let endpoint = self.state.update_endpoint().to_string();
        let pubkey = self.state.update_pubkey().map(str::to_string);
        let version = env!("CARGO_PKG_VERSION").to_string();

        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move {
                    updater::check_for_updates_blocking(&endpoint, pubkey.as_deref(), &version)
                })
                .await;

            let _ = this.update(cx, |app, cx| {
                app.state.update_checking = false;
                match res {
                    Ok(r) => {
                        app.state.update_result = Some(r);
                        app.state.update_error = None;
                    }
                    Err(e) => {
                        app.state.update_error = Some(e);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn trigger_update_download(&mut self, cx: &mut Context<Self>) {
        let Some(UpdateCheckResult::Available {
            version,
            url: Some(url),
            signature: Some(signature),
            ..
        }) = self.state.update_result.clone()
        else {
            self.state.set_toast(
                Fit::Warn,
                "Selected update has no signed binary URL for this OS.",
            );
            return;
        };
        let Some(pubkey) = self.state.update_pubkey() else {
            return;
        };
        if self.state.settings_ui.update_installing {
            return;
        }
        self.state.settings_ui.update_installing = true;
        self.state
            .settings_ui
            .update_log
            .push(format!("Downloading Mistel {version}..."));
        cx.notify();

        let pubkey_s = pubkey.to_string();
        let data_dir = self.state.paths.data_dir.clone();
        let guard_ctrl = self.state.update_install_ctrl.clone();
        let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move {
                    let _guard = guard_ctrl.begin()?;
                    let bytes = updater::download_and_verify_blocking(
                        &url,
                        &pubkey_s,
                        &signature,
                        cancel,
                        &|_| {},
                    )?;
                    let updates_dir = data_dir.join("updates");
                    std::fs::create_dir_all(&updates_dir).map_err(|e| e.to_string())?;
                    let file_name = url.rsplit('/').next().unwrap_or("mistel-update.bin");
                    let dest = updates_dir.join(file_name);
                    std::fs::write(&dest, &bytes).map_err(|e| e.to_string())?;
                    Ok::<_, String>(dest)
                })
                .await;

            let _ = this.update(cx, |app, cx| {
                app.state.settings_ui.update_installing = false;
                match res {
                    Ok(dest) => {
                        let msg = format!("Verified update saved to {}", dest.display());
                        app.state.settings_ui.update_log.push(msg.clone());
                        app.state.set_toast(Fit::Ok, msg);
                    }
                    Err(e) => {
                        app.state.settings_ui.update_log.push(e.clone());
                        app.state.set_toast(Fit::Bad, format!("Update failed: {e}"));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn run_palette_action(&mut self, id: &str, cx: &mut Context<Self>) {
        self.state.palette_open = false;
        self.state.palette_query.clear();
        self.state.palette_selected = 0;
        match id {
            "go-projects" => {
                self.state.set_mode(AppMode::Studio);
                self.state.go_screen(ScreenId::Projects);
            }
            "go-library" => self.state.go_screen(ScreenId::Library),
            "go-packs" => {
                self.state.set_mode(AppMode::Player);
                self.state.go_screen(ScreenId::Packs);
            }
            "go-editor" => {
                self.state.set_mode(AppMode::Studio);
                self.state.go_screen(ScreenId::Editor);
            }
            "go-tools" => {
                self.state.set_mode(AppMode::Studio);
                self.state.go_screen(ScreenId::Tools);
            }
            "go-devices" => self.state.go_screen(ScreenId::Devices),
            "go-settings" => self.state.go_screen(ScreenId::Settings),
            "scan-library" => self.trigger_library_scan(cx),
            "mode-toggle" => {
                let next = match self.state.settings.app_mode {
                    AppMode::Player => AppMode::Studio,
                    AppMode::Studio => AppMode::Player,
                };
                self.state.set_mode(next);
            }
            "theme-toggle" => {
                let next = match self.state.settings.theme {
                    mistel_runtime::ThemeMode::Dark => mistel_runtime::ThemeMode::Light,
                    _ => mistel_runtime::ThemeMode::Dark,
                };
                self.state.set_theme(next);
            }
            "check-updates" => {
                self.state.settings_section = SettingsSection::Updates;
                self.state.go_screen(ScreenId::Settings);
                self.trigger_update_check(cx);
            }
            "rerun-setup" => self.state.reopen_setup(),
            _ => {}
        }
        cx.notify();
    }

    fn handle_key_down(
        &mut self,
        event: &KeyDownEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = event.keystroke.key.as_str();
        let ctrl = event.keystroke.modifiers.control || event.keystroke.modifiers.platform;

        if ctrl && key.eq_ignore_ascii_case("k") && matches!(self.state.stage, AppStage::Shell) {
            self.state.palette_open = !self.state.palette_open;
            self.state.palette_query.clear();
            self.state.palette_selected = 0;
            self.state.active_input = None;
            cx.notify();
            return;
        }

        if ctrl && key.eq_ignore_ascii_case("s") && self.state.screen == ScreenId::Editor {
            crate::screens::editor::save_active_tab(self);
            cx.notify();
            return;
        }

        if self.state.palette_open {
            match key {
                "escape" => {
                    self.state.palette_open = false;
                    self.state.palette_query.clear();
                    cx.notify();
                }
                "backspace" => {
                    self.state.palette_query.pop();
                    self.state.palette_selected = 0;
                    cx.notify();
                }
                "up" => {
                    let count = filter_palette_actions(&self.state.palette_query).len();
                    if count > 0 {
                        self.state.palette_selected = self
                            .state
                            .palette_selected
                            .checked_sub(1)
                            .unwrap_or(count - 1);
                        cx.notify();
                    }
                }
                "down" => {
                    let count = filter_palette_actions(&self.state.palette_query).len();
                    if count > 0 {
                        self.state.palette_selected = (self.state.palette_selected + 1) % count;
                        cx.notify();
                    }
                }
                "enter" => {
                    let items = filter_palette_actions(&self.state.palette_query);
                    if let Some(act) = items.get(self.state.palette_selected) {
                        self.run_palette_action(act.id, cx);
                    }
                }
                _ => {
                    if let Some(ch) = &event.keystroke.key_char {
                        if !ctrl && !ch.chars().any(char::is_control) {
                            self.state.palette_query.push_str(ch);
                            self.state.palette_selected = 0;
                            cx.notify();
                        }
                    }
                }
            }
            return;
        }

        if key == "escape" && self.state.active_input.is_some() {
            self.state.active_input = None;
            cx.notify();
            return;
        }

        if let Some(field) = self.state.active_field_mut() {
            if field.handle_key(event, cx) {
                if self.state.active_input == Some(crate::state::InputId::EditorSource) {
                    if let Some(tab) = self
                        .state
                        .editor_ui
                        .tabs
                        .get_mut(self.state.editor_ui.active_tab)
                    {
                        tab.dirty = true;
                        tab.parsed = Some(mistel_runtime::editor::parse(&tab.source.value));
                    }
                }
                cx.notify();
            }
            return;
        }

        if matches!(self.state.stage, AppStage::Setup) && key == "enter" {
            let total = self.state.active_setup_steps().len();
            if self.state.setup_step_idx + 1 >= total {
                self.state.finish_setup();
                cx.notify();
            }
        }
    }

    fn advance_morph(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<f32> {
        let motion = self.state.settings.motion;
        match self.state.stage {
            AppStage::MorphToShell { started_at } => {
                let (eased, done) = motion::morph_progress(started_at, motion);
                if done {
                    self.state.stage = AppStage::Shell;
                    None
                } else {
                    let entity = cx.entity_id();
                    window.on_next_frame(move |_, cx| cx.notify(entity));
                    Some(eased)
                }
            }
            AppStage::MorphToSetup { started_at } => {
                let (eased, done) = motion::morph_progress(started_at, motion);
                if done {
                    self.state.stage = AppStage::Setup;
                    None
                } else {
                    let entity = cx.entity_id();
                    window.on_next_frame(move |_, cx| cx.notify(entity));
                    Some(1.0 - eased)
                }
            }
            _ => None,
        }
    }

    /// Top `38px` bar over the right content column ONLY (sidebar runs uninterrupted to top-left).
    pub fn render_content_titlebar(
        &mut self,
        p: &Palette,
        in_shell: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let is_max = window.is_maximized();
        let active_place = if in_shell {
            self.state.screen.label()
        } else {
            "Mistel Setup"
        };
        let motion_mode = self.state.settings.motion;

        div()
            .h(px(38.0))
            .w_full()
            .flex_none()
            .bg(p.paper)
            .border_b_1()
            .border_color(p.rule)
            .flex()
            .items_center()
            .child(
                div()
                    .px_6()
                    .h_full()
                    .flex()
                    .items_center()
                    .gap_2()
                    .window_control_area(WindowControlArea::Drag)
                    .child(
                        div()
                            .text_xs()
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(p.ink2)
                            .child(active_place),
                    ),
            )
            .child(
                div()
                    .flex_1()
                    .h_full()
                    .window_control_area(WindowControlArea::Drag),
            )
            .when(in_shell, |d| {
                d.child(
                    div()
                        .id("titlebar-search")
                        .w(px(340.0))
                        .h(px(26.0))
                        .px_2p5()
                        .rounded(px(5.0))
                        .border_1()
                        .border_color(p.rule)
                        .bg(p.wash)
                        .flex()
                        .flex_none()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .cursor_pointer()
                        .hover(|s| s.border_color(p.rule2).bg(p.paper))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.state.palette_open = true;
                            this.state.palette_query.clear();
                            this.state.palette_selected = 0;
                            this.state.active_input = None;
                            cx.notify();
                        }))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(icon(Icon::Search, 13.0, p.ink3))
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(p.ink3)
                                        .child("Search games, cheats or run a command"),
                                ),
                        )
                        .child(
                            div()
                                .font_family(self.state.fonts.mono.clone())
                                .text_xs()
                                .text_color(p.ink2)
                                .child("Ctrl K"),
                        ),
                )
            })
            .child(
                div()
                    .flex_1()
                    .h_full()
                    .window_control_area(WindowControlArea::Drag),
            )
            .when(in_shell, |d| {
                d.child(div().pr_2().child(icon_segment(
                    "titlebar-mode-seg",
                    &[
                        (AppMode::Player, "Player", Some(Icon::ModePlayer)),
                        (AppMode::Studio, "Studio", Some(Icon::ModeStudio)),
                    ],
                    self.state.settings.app_mode,
                    p,
                    motion_mode,
                    cx.listener_val(|this, val: AppMode, _, cx| {
                        this.state.set_mode(val);
                        cx.notify();
                    }),
                )))
            })
            .child(
                div()
                    .h_full()
                    .flex_none()
                    .flex()
                    .items_center()
                    .child(win_control_btn(
                        "win-min",
                        Icon::WinMinimize,
                        WindowControlArea::Min,
                        false,
                        p,
                        |w, _| w.minimize_window(),
                    ))
                    .child(win_control_btn(
                        "win-max",
                        if is_max {
                            Icon::WinRestore
                        } else {
                            Icon::WinMaximize
                        },
                        WindowControlArea::Max,
                        false,
                        p,
                        |w, _| w.zoom_window(),
                    ))
                    .child(win_control_btn(
                        "win-close",
                        Icon::WinClose,
                        WindowControlArea::Close,
                        true,
                        p,
                        |w, _| w.remove_window(),
                    )),
            )
    }

    pub fn render_status_bar(&self, p: &Palette) -> Div {
        let adb_label = if let Some(serial) = &self.state.devices_ui.selected_serial {
            format!("Device {serial}")
        } else if self.state.adb_path.is_some() {
            "ADB ready".to_string()
        } else {
            "ADB missing".to_string()
        };
        let adb_fit =
            if self.state.devices_ui.selected_serial.is_some() || self.state.adb_path.is_some() {
                Fit::Ok
            } else {
                Fit::Off
            };

        let mid_summary = match self.state.settings.app_mode {
            AppMode::Player => {
                let n = self
                    .state
                    .library_ui
                    .index
                    .as_ref()
                    .map(|i| i.files.len() + i.packs.len())
                    .unwrap_or(0);
                format!(
                    "{n} library items | {} dump folders",
                    self.state.settings.dump_folders.len()
                )
            }
            AppMode::Studio => {
                let eng = self
                    .state
                    .active_engine()
                    .map(|e| e.name.as_str())
                    .unwrap_or("Universal");
                format!("{eng} | {} dumps", self.state.settings.dump_folders.len())
            }
        };

        let key_status = if self.state.key_count > 0 {
            format!("{} signing keys", self.state.key_count)
        } else {
            "No signing keys".to_string()
        };

        let seg = |el: gpui::AnyElement| {
            div()
                .h_full()
                .px_2p5()
                .border_r_1()
                .border_color(p.bar_rule)
                .flex()
                .items_center()
                .child(el)
        };

        div()
            .w_full()
            .h(px(26.0))
            .flex_none()
            .bg(p.bar_bg)
            .text_color(p.bar_text)
            .font_family(self.state.fonts.mono.clone())
            .text_xs()
            .flex()
            .items_center()
            .child(seg(div()
                .flex()
                .items_center()
                .gap_2()
                .child(state_badge(adb_fit, adb_label, p))
                .into_any_element()))
            .child(seg(div().child(mid_summary).into_any_element()))
            .child(seg(div().child(key_status).into_any_element()))
            .child(div().flex_1())
            .child(
                div()
                    .h_full()
                    .px_3()
                    .border_l_1()
                    .border_color(p.bar_rule)
                    .flex()
                    .items_center()
                    .child(format!("Mistel {}", env!("CARGO_PKG_VERSION"))),
            )
            .child(
                div()
                    .h_full()
                    .px_3()
                    .border_l_1()
                    .border_color(p.bar_rule)
                    .flex()
                    .items_center()
                    .child("mncf/1"),
            )
    }

    pub fn update_status_text(&self) -> String {
        if self.state.update_checking {
            return "Checking...".to_string();
        }
        if let Some(err) = &self.state.update_error {
            return format!("Check failed: {err}");
        }
        match &self.state.update_result {
            None => "Not checked yet".to_string(),
            Some(UpdateCheckResult::Off) => "Updates disabled in this build".to_string(),
            Some(UpdateCheckResult::Current) => {
                format!("Up to date ({})", env!("CARGO_PKG_VERSION"))
            }
            Some(UpdateCheckResult::Available { version, .. }) => {
                format!("Mistel {version} is available")
            }
        }
    }
}

fn win_control_btn(
    id: &'static str,
    ic: Icon,
    area: WindowControlArea,
    is_close: bool,
    p: &Palette,
    on_click_unix: impl Fn(&mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let hover_bg = if is_close {
        if p.is_dark {
            p.bad
        } else {
            p.ink
        }
    } else {
        p.wash
    };
    let hover_icon = if is_close {
        gpui::rgb(0xffffff).into()
    } else {
        p.ink
    };
    let group_name = id;

    let el = div()
        .id(id)
        .group(group_name)
        .w(px(46.0))
        .h_full()
        .window_control_area(area)
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .hover(move |s| s.bg(hover_bg))
        .child(icon(ic, 13.0, p.ink2).group_hover(group_name, move |s| s.text_color(hover_icon)));

    #[cfg(not(target_os = "windows"))]
    {
        el.on_click(move |_, window, cx| on_click_unix(window, cx))
    }
    #[cfg(target_os = "windows")]
    {
        let _ = on_click_unix;
        el
    }
}

impl Render for MistelApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.palette(window);
        let morph_t = self.advance_morph(window, cx);
        let win_width = f32::from(window.viewport_size().width).max(900.0);
        let setup_w = (win_width * 0.38).clamp(280.0, 440.0);

        let in_shell = matches!(self.state.stage, AppStage::Shell);

        let main_row = if in_shell {
            self.render_shell(window, cx)
        } else {
            self.render_setup(&p, morph_t, setup_w, window, cx)
        };

        let mut root = div()
            .id("mistel-root")
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(Self::handle_key_down))
            .font_family(self.state.fonts.sans.clone())
            .size_full()
            .flex()
            .flex_col()
            .bg(p.paper)
            .text_color(p.ink)
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .min_w_0()
                    .w_full()
                    .flex()
                    .child(main_row),
            );

        if in_shell {
            root = root.child(self.render_status_bar(&p));
        }

        if let Some(toast) = self.state.toast.clone() {
            let banner = toast_banner(
                toast.gen,
                toast.kind,
                &toast.message,
                &p,
                self.state.settings.motion,
                cx.listener(|this, _, _, cx| {
                    this.state.toast = None;
                    cx.notify();
                }),
            );
            root = root.child(
                div()
                    .absolute()
                    .right_4()
                    .bottom(px(if in_shell { 38.0 } else { 18.0 }))
                    .child(banner),
            );
        }

        if self.state.palette_open && in_shell {
            root = root.child(self.render_command_palette(&p, cx));
        }

        // Unused import guard for mistel_mark in app.rs if not used directly here.
        let _ = mistel_mark;

        root
    }
}
