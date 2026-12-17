//! Root GPUI application entity: window chrome, morph driver, background hotplug & file watchers,
//! drag-resize coordination, keyboard shortcuts, and interactive StatusBar.

use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::mpsc;
use std::sync::Arc;
use std::time::Duration;

use gpui::{
    div, prelude::*, px, App, Context, Div, FocusHandle, KeyDownEvent, MouseButton, MouseMoveEvent,
    MouseUpEvent, Window, WindowControlArea,
};
use mistel_runtime::device::adb::{Link, Program, Reach};
use mistel_runtime::device::install as adb_install;
use mistel_runtime::device::{self, Seen};
use mistel_runtime::library::{self, Config as LibConfig};
use mistel_runtime::settings::AppMode;
use mistel_runtime::toolchain;
use mistel_runtime::updater::{self, DownloadProgress, UpdateCheckResult};
use mistel_runtime::{AppPaths, UpdateSchedule};

use crate::assets::FontSet;
use crate::components::{icon_segment, kbd_chip, toast_banner, Fit};
use crate::icons::{icon, mistel_mark, Icon};
use crate::motion;
use crate::setup::SegmentExt;
use crate::state::{
    collect_project_snapshot, AppDialog, AppStage, DrawerTab, LastConsoleAction, MistelState,
    PaletteTarget, ResizeDrag, ScreenId, SettingsSection, StatusPopover, WorkspaceTab,
};
use crate::streaming::StreamingRecompRunner;
use crate::theme::{DensityMetrics, Palette};

pub struct MistelApp {
    pub state: MistelState,
    pub focus_handle: FocusHandle,
    _instance_guard: Option<mistel_runtime::instance::InstanceGuard>,
    instance_rx: Option<mpsc::Receiver<Vec<PathBuf>>>,
}

impl MistelApp {
    pub fn new(
        paths: AppPaths,
        fonts: FontSet,
        startup_paths: Vec<PathBuf>,
        instance_guard: Option<mistel_runtime::instance::InstanceGuard>,
        instance_rx: Option<mpsc::Receiver<Vec<PathBuf>>>,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut state = MistelState::load(paths, fonts);
        if matches!(state.stage, AppStage::Shell) {
            let cfg = LibConfig {
                folders: state.settings.folders.clone(),
                dump_folders: state.settings.dump_folders.clone(),
                targets: state.settings.targets.clone(),
            };
            if !cfg.folders.is_empty() {
                let runs = state.library_runs.clone();
                if let Ok(idx) = library::scan(&runs, &cfg, &|_, _| {}) {
                    let count = idx.files.len() + idx.packs.len();
                    state.library_ui.index = Some(idx);
                    state.push_activity(
                        Fit::Ok,
                        "library",
                        format!("Indexed {count} item(s) on startup."),
                    );
                }
            }

            let initial_screen = state.screen;
            let initial_mode = state.settings.app_mode;
            let saved_tabs = mistel_runtime::instance::load_open_tabs(&state.paths.data_dir);
            if !saved_tabs.is_empty() {
                for p in saved_tabs {
                    state.open_file_in_editor(p);
                }
                if startup_paths.is_empty() {
                    state.set_mode(initial_mode);
                    state.screen = initial_screen;
                }
            }
        }
        let mut opened_startup = false;
        for p in startup_paths {
            if state.open_external_path(p) {
                opened_startup = true;
            }
        }
        let run_startup_update_check = matches!(state.stage, AppStage::Shell)
            && state.settings.update_schedule != UpdateSchedule::Manual;
        let focus_handle = cx.focus_handle();

        // Background watcher loop: streams console lines (~120ms when active), watches project tree (~1.2s) and ADB (~3.6s).
        cx.spawn(async move |this, cx| {
            let mut slow_tick: u64 = 0;
            let mut fast_sub: u64 = 0;
            loop {
                let streaming_now = this
                    .update(cx, |app, cx| {
                        if app.flush_console_stream() {
                            cx.notify();
                        }
                        app.state.console_stream_rx.is_some()
                    })
                    .unwrap_or(false);

                let sleep_ms = if streaming_now { 120 } else { 1200 };
                cx.background_executor()
                    .timer(Duration::from_millis(sleep_ms))
                    .await;

                if streaming_now {
                    fast_sub = fast_sub.wrapping_add(1);
                    if !fast_sub.is_multiple_of(10) {
                        continue;
                    }
                } else {
                    fast_sub = 0;
                }
                slow_tick = slow_tick.wrapping_add(1);

                let maybe_job = this
                    .update(cx, |app, _| {
                        if !matches!(app.state.stage, AppStage::Shell) {
                            return None;
                        }
                        let proj_dir = if app.state.watcher_active {
                            app.state
                                .projects_ui
                                .project
                                .as_ref()
                                .map(|p| PathBuf::from(&p.project_dir))
                        } else {
                            None
                        };
                        let check_adb = slow_tick.is_multiple_of(3);
                        let adb_path = if check_adb {
                            app.state.adb_path.as_ref().map(PathBuf::from)
                        } else {
                            None
                        };
                        let managed = app.state.devices_ui.adb_status.managed;
                        if proj_dir.is_none() && adb_path.is_none() {
                            None
                        } else {
                            Some((proj_dir, adb_path, managed))
                        }
                    })
                    .ok()
                    .flatten();

                let Some((proj_dir, adb_path, managed)) = maybe_job else {
                    continue;
                };

                let snap_res = cx
                    .background_executor()
                    .spawn(async move {
                        let tree = proj_dir.as_deref().map(collect_project_snapshot);
                        let disc = adb_path.map(|path| {
                            let prog = Program(path.clone());
                            device::discover_with(&prog, &path, managed, &Seen::default())
                        });
                        (tree, disc)
                    })
                    .await;

                let ok = this
                    .update(cx, |app, cx| {
                        let mut dirty = false;
                        if let Some((nodes, map)) = snap_res.0 {
                            let prev_len = app.state.live_changes.len();
                            let same = app.state.projects_ui.file_snapshot == map;
                            if !same {
                                let seed = app.state.projects_ui.file_snapshot.is_empty();
                                app.state.apply_project_snapshot(nodes, map, seed);
                                if app.state.live_changes.len() > prev_len {
                                    dirty = true;
                                }
                            }
                        }

                        if let Some(disc) = snap_res.1 {
                            let seeded = app.state.adb_watcher_seeded;
                            if !seeded {
                                for d in &disc.devices {
                                    app.state.known_device_serials.insert(d.serial.clone());
                                }
                                app.state.adb_watcher_seeded = true;
                                if app.state.devices_ui.selected_serial.is_none() {
                                    if let Some(first) = disc
                                        .devices
                                        .iter()
                                        .find(|d| d.reach == Reach::Ready)
                                        .or_else(|| disc.devices.first())
                                    {
                                        app.state.devices_ui.selected_serial =
                                            Some(first.serial.clone());
                                    }
                                }
                                app.state.devices_ui.discovery = Some(disc);
                                dirty = true;
                            } else {
                                let current_serials: std::collections::HashSet<String> =
                                    disc.devices.iter().map(|d| d.serial.clone()).collect();
                                let mut newly_connected = None;
                                for d in &disc.devices {
                                    if d.reach == Reach::Ready
                                        && !app.state.known_device_serials.contains(&d.serial)
                                    {
                                        newly_connected = Some(d.clone());
                                        break;
                                    }
                                }
                                if let Some(dev) = newly_connected {
                                    let model =
                                        dev.model.clone().unwrap_or_else(|| dev.serial.clone());
                                    let is_wifi = matches!(dev.link, Link::Network);
                                    app.state.push_activity(
                                        Fit::Ok,
                                        "device",
                                        format!("Connected {model} ({})", dev.serial),
                                    );
                                    if app.state.active_dialog.is_none() {
                                        app.state.open_dialog(AppDialog::DeviceConnected {
                                            serial: dev.serial.clone(),
                                            model,
                                            is_wifi,
                                        });
                                    }
                                    dirty = true;
                                }
                                if app
                                    .state
                                    .devices_ui
                                    .discovery
                                    .as_ref()
                                    .map(|prev| prev.devices.len())
                                    != Some(disc.devices.len())
                                {
                                    dirty = true;
                                }
                                app.state.known_device_serials = current_serials;
                                app.state.devices_ui.discovery = Some(disc);
                            }
                        }

                        if dirty {
                            cx.notify();
                        }
                    })
                    .is_ok();

                if !ok {
                    break;
                }
            }
        })
        .detach();

        // Lightweight caret blink & single-instance IPC driver.
        cx.spawn(async move |this, cx| {
            let mut last_vis = true;
            loop {
                let res = this.update(cx, |app, cx| {
                    let focused = app.state.active_input.is_some() || app.state.palette_open;
                    let vis = app.state.caret_visible();
                    let ipc_dirty = app.drain_instance_paths();
                    if ipc_dirty || (focused && vis != last_vis) {
                        cx.notify();
                    }
                    (focused, vis, app.instance_rx.is_some())
                });
                let Ok((focused, vis, has_ipc)) = res else {
                    break;
                };
                last_vis = if focused { vis } else { false };
                let sleep_ms = if focused {
                    100
                } else if has_ipc {
                    200
                } else {
                    400
                };
                cx.background_executor()
                    .timer(Duration::from_millis(sleep_ms))
                    .await;
            }
        })
        .detach();

        if run_startup_update_check {
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(Duration::from_secs(2)).await;
                let _ = this.update(cx, |app, cx| {
                    app.trigger_update_check(cx);
                });
            })
            .detach();
        }

        let mut app = Self {
            state,
            focus_handle,
            _instance_guard: instance_guard,
            instance_rx,
        };
        if opened_startup && app.state.screen == ScreenId::Editor {
            crate::screens::editor::sync_form_name(&mut app);
        }
        app
    }

    pub fn drain_instance_paths(&mut self) -> bool {
        let mut incoming = Vec::new();
        if let Some(rx) = self.instance_rx.as_ref() {
            while let Ok(batch) = rx.try_recv() {
                incoming.extend(batch);
            }
        }
        if incoming.is_empty() {
            return false;
        }
        let mut opened = false;
        for p in incoming {
            if self.state.open_external_path(p) {
                opened = true;
            }
        }
        if opened && self.state.screen == ScreenId::Editor {
            crate::screens::editor::sync_form_name(self);
        }
        opened
    }

    pub fn palette(&self, window: &Window) -> Palette {
        Palette::resolve(&self.state.settings, window.appearance())
    }

    pub fn density(&self) -> DensityMetrics {
        DensityMetrics::from_density(self.state.settings.density)
    }

    pub fn begin_console_stream(
        &mut self,
        label: impl Into<String>,
        source: impl Into<String>,
        action: Option<LastConsoleAction>,
    ) -> StreamingRecompRunner {
        let (tx, rx) = mpsc::channel::<(Fit, String, String)>();
        let cancel = Arc::new(AtomicBool::new(false));
        self.state.console_stream_rx = Some(rx);
        self.state.console_cancel = Some(cancel.clone());
        self.state.console_running_label = Some(label.into());
        if let Some(act) = action {
            self.state.last_console_action = Some(act);
        }
        self.state.closing_drawer = None;
        self.state.drawer_open = true;
        self.state.drawer_tab = DrawerTab::Output;
        StreamingRecompRunner::new(tx, source, cancel)
    }

    pub fn flush_console_stream(&mut self) -> bool {
        let mut drained = Vec::new();
        if let Some(rx) = self.state.console_stream_rx.as_ref() {
            while let Ok(item) = rx.try_recv() {
                drained.push(item);
            }
        }
        let changed = !drained.is_empty();
        for (lvl, src, msg) in drained {
            self.state.push_activity(lvl, &src, msg);
        }
        changed
    }

    pub fn end_console_stream(&mut self) {
        self.flush_console_stream();
        self.state.console_stream_rx = None;
        self.state.console_cancel = None;
        self.state.console_running_label = None;
    }

    /// Launches a native folder picker off the GPUI App borrow thread to prevent nested-loop `RefCell` panics.
    pub fn spawn_pick_folder(
        &mut self,
        title: &'static str,
        cx: &mut Context<Self>,
        on_picked: impl FnOnce(&mut Self, PathBuf, &mut Context<Self>) + 'static,
    ) {
        let (tx, rx) = std::sync::mpsc::channel::<Option<PathBuf>>();
        std::thread::spawn(move || {
            let picked = rfd::FileDialog::new().set_title(title).pick_folder();
            let _ = tx.send(picked);
        });
        cx.spawn(async move |this, cx| {
            let picked = cx
                .background_executor()
                .spawn(async move { rx.recv().ok().flatten() })
                .await;
            if let Some(path) = picked {
                let _ = this.update(cx, |app, cx| {
                    on_picked(app, path, cx);
                    cx.notify();
                });
            }
        })
        .detach();
    }

    /// Launches a native single-file picker off the GPUI App borrow thread.
    pub fn spawn_pick_file(
        &mut self,
        title: &'static str,
        filter_name: &'static str,
        extensions: &'static [&'static str],
        cx: &mut Context<Self>,
        on_picked: impl FnOnce(&mut Self, PathBuf, &mut Context<Self>) + 'static,
    ) {
        let (tx, rx) = std::sync::mpsc::channel::<Option<PathBuf>>();
        std::thread::spawn(move || {
            let mut dlg = rfd::FileDialog::new().set_title(title);
            if !extensions.is_empty() {
                dlg = dlg.add_filter(filter_name, extensions);
            }
            let _ = tx.send(dlg.pick_file());
        });
        cx.spawn(async move |this, cx| {
            let picked = cx
                .background_executor()
                .spawn(async move { rx.recv().ok().flatten() })
                .await;
            if let Some(path) = picked {
                let _ = this.update(cx, |app, cx| {
                    on_picked(app, path, cx);
                    cx.notify();
                });
            }
        })
        .detach();
    }

    /// Launches a native multi-file picker off the GPUI App borrow thread.
    pub fn spawn_pick_files(
        &mut self,
        title: &'static str,
        filter_name: &'static str,
        extensions: &'static [&'static str],
        cx: &mut Context<Self>,
        on_picked: impl FnOnce(&mut Self, Vec<PathBuf>, &mut Context<Self>) + 'static,
    ) {
        let (tx, rx) = std::sync::mpsc::channel::<Option<Vec<PathBuf>>>();
        std::thread::spawn(move || {
            let mut dlg = rfd::FileDialog::new().set_title(title);
            if !extensions.is_empty() {
                dlg = dlg.add_filter(filter_name, extensions);
            }
            let _ = tx.send(dlg.pick_files());
        });
        cx.spawn(async move |this, cx| {
            let picked = cx
                .background_executor()
                .spawn(async move { rx.recv().ok().flatten() })
                .await;
            if let Some(paths) = picked {
                if !paths.is_empty() {
                    let _ = this.update(cx, |app, cx| {
                        on_picked(app, paths, cx);
                        cx.notify();
                    });
                }
            }
        })
        .detach();
    }

    /// Launches a native save-file dialog off the GPUI App borrow thread.
    #[allow(dead_code)]
    pub fn spawn_save_file(
        &mut self,
        title: &'static str,
        default_name: String,
        filter_name: &'static str,
        extensions: &'static [&'static str],
        cx: &mut Context<Self>,
        on_picked: impl FnOnce(&mut Self, PathBuf, &mut Context<Self>) + 'static,
    ) {
        let (tx, rx) = std::sync::mpsc::channel::<Option<PathBuf>>();
        std::thread::spawn(move || {
            let mut dlg = rfd::FileDialog::new()
                .set_title(title)
                .set_file_name(&default_name);
            if !extensions.is_empty() {
                dlg = dlg.add_filter(filter_name, extensions);
            }
            let _ = tx.send(dlg.save_file());
        });
        cx.spawn(async move |this, cx| {
            let picked = cx
                .background_executor()
                .spawn(async move { rx.recv().ok().flatten() })
                .await;
            if let Some(path) = picked {
                let _ = this.update(cx, |app, cx| {
                    on_picked(app, path, cx);
                    cx.notify();
                });
            }
        })
        .detach();
    }

    /// Writes `text` to clipboard and turns matching `copy_btn` into a checkmark for ~1.5s.
    pub fn trigger_copy_feedback(&mut self, tag: &str, text: String, cx: &mut Context<Self>) {
        cx.write_to_clipboard(gpui::ClipboardItem::new_string(text));
        self.state.copy_seq = self.state.copy_seq.wrapping_add(1);
        let seq = self.state.copy_seq;
        self.state.copied_tag = Some(tag.to_string());
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(1500))
                .await;
            let _ = this.update(cx, |app, cx| {
                if app.state.copy_seq == seq {
                    app.state.copied_tag = None;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub fn trigger_library_scan(&mut self, cx: &mut Context<Self>) {
        if self.state.library_ui.scanning {
            return;
        }
        self.state.library_ui.scanning = true;
        self.state.library_ui.scan_error = None;
        self.state.library_ui.scan_progress = (0, 0);
        self.state
            .push_activity(Fit::Ok, "library", "Scanning configured folders...");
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
                        let msg = format!("Scanned {count} entries in library.");
                        app.state.push_activity(Fit::Ok, "library", msg.clone());
                        app.state.set_toast(Fit::Ok, msg);
                    }
                    Err(e) => {
                        let msg = e.to_string();
                        app.state.library_ui.scan_error = Some(msg.clone());
                        app.state
                            .push_activity(Fit::Bad, "library", format!("Scan failed: {msg}"));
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
        self.state
            .push_activity(Fit::Ok, "toolchain", "Installing managed toolchain...");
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
                                app.state
                                    .settings_ui
                                    .toolchain_log
                                    .push(prog.message.clone());
                                app.state.push_activity(Fit::Ok, "toolchain", prog.message);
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
                    .timer(Duration::from_millis(80))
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
                        app.state.push_activity(Fit::Ok, "toolchain", msg.clone());
                        app.state.set_toast(Fit::Ok, msg);
                    }
                    Err(e) => {
                        app.state.settings_ui.toolchain_log.push(e.clone());
                        app.state.push_activity(
                            Fit::Bad,
                            "toolchain",
                            format!("Setup failed: {e}"),
                        );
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
        self.state.push_activity(
            Fit::Ok,
            "device",
            "Installing managed platform-tools (ADB)...",
        );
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
                        let msg = format!("ADB ready ({ver})");
                        app.state.push_activity(Fit::Ok, "device", msg.clone());
                        app.state.set_toast(Fit::Ok, msg);
                    }
                    Err(e) => {
                        app.state.devices_ui.last_error = Some(e.clone());
                        app.state.push_activity(
                            Fit::Bad,
                            "device",
                            format!("ADB install failed: {e}"),
                        );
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
                        let signed = matches!(
                            r,
                            UpdateCheckResult::Available {
                                url: Some(_),
                                signature: Some(_),
                                ..
                            }
                        );
                        if let UpdateCheckResult::Available { ref version, .. } = r {
                            app.state.push_activity(
                                Fit::Ok,
                                "updater",
                                format!("Update available: Mistel {version}"),
                            );
                        }
                        app.state.update_result = Some(r);
                        app.state.update_error = None;
                        // Fetch and verify it right away, so the update is one restart away.
                        if signed && app.state.settings_ui.downloaded_update_path.is_none() {
                            app.trigger_update_download(cx);
                        }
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
        self.state.settings_ui.update_progress = Some((0, None));
        self.state.settings_ui.downloaded_update_path = None;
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
            let (tx, rx) = std::sync::mpsc::channel::<DownloadProgress>();
            let url_dl = url.clone();
            let handle = cx.background_executor().spawn(async move {
                let _guard = guard_ctrl.begin()?;
                let bytes = updater::download_and_verify_blocking(
                    &url_dl,
                    &pubkey_s,
                    &signature,
                    cancel,
                    &|prog| {
                        let _ = tx.send(prog);
                    },
                )?;
                let updates_dir = data_dir.join("updates");
                let _ = std::fs::remove_dir_all(&updates_dir);
                std::fs::create_dir_all(&updates_dir).map_err(|e| e.to_string())?;
                let candidate = url_dl
                    .rsplit('/')
                    .next()
                    .and_then(|s| s.split('?').next())
                    .unwrap_or("");
                let file_name = if updater::is_safe_update_filename(candidate) {
                    candidate
                } else {
                    "mistel-update.bin"
                };
                let dest = updates_dir.join(file_name);
                std::fs::write(&dest, &bytes).map_err(|e| e.to_string())?;
                Ok::<_, String>(dest)
            });

            loop {
                let mut latest: Option<DownloadProgress> = None;
                let mut disconnected = false;
                loop {
                    match rx.try_recv() {
                        Ok(p) => latest = Some(p),
                        Err(std::sync::mpsc::TryRecvError::Empty) => break,
                        Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                            disconnected = true;
                            break;
                        }
                    }
                }
                if let Some(p) = latest {
                    let _ = this.update(cx, |app, cx| {
                        app.state.settings_ui.update_progress = Some((p.done_bytes, p.total_bytes));
                        cx.notify();
                    });
                }
                if disconnected {
                    break;
                }
                cx.background_executor()
                    .timer(Duration::from_millis(80))
                    .await;
            }

            let res = handle.await;
            let _ = this.update(cx, |app, cx| {
                app.state.settings_ui.update_installing = false;
                app.state.settings_ui.update_progress = None;
                match res {
                    Ok(dest) => {
                        app.state.settings_ui.downloaded_update_path = Some(dest.clone());
                        let msg = format!("Verified update ready at {}", dest.display());
                        app.state.settings_ui.update_log.push(msg.clone());
                        app.state.push_activity(Fit::Ok, "updater", msg);
                        app.state.set_toast(
                            Fit::Ok,
                            format!("Mistel {version} is ready: click the version in the status bar to restart and update."),
                        );
                    }
                    Err(e) => {
                        app.state.settings_ui.update_log.push(e.clone());
                        app.state.push_activity(
                            Fit::Bad,
                            "updater",
                            format!("Download failed: {e}"),
                        );
                        app.state.set_toast(Fit::Bad, format!("Update failed: {e}"));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn launch_downloaded_update(&mut self, cx: &mut Context<Self>) {
        let Some(path) = self.state.settings_ui.downloaded_update_path.clone() else {
            self.state
                .set_toast(Fit::Warn, "Download a verified update first.");
            cx.notify();
            return;
        };
        if let Some(dir) = in_place_install_dir().filter(|_| updater::is_setup_exe(&path)) {
            if self.has_unsaved_work() {
                self.state.set_toast(
                    Fit::Warn,
                    "Save your open files first, then restart to update.",
                );
                cx.notify();
                return;
            }
            match updater::start_silent_update(&path, &dir, std::process::id()) {
                // The installer waits for this process to end, replaces the files and starts Mistel again.
                Ok(()) => cx.quit(),
                Err(e) => {
                    self.state.settings_ui.update_log.push(e.clone());
                    self.state.push_activity(Fit::Bad, "updater", e.clone());
                    self.state.set_toast(Fit::Bad, e);
                    cx.notify();
                }
            }
            return;
        }
        match updater::launch_verified_update(&path) {
            Ok(msg) => {
                self.state.settings_ui.update_log.push(msg.clone());
                self.state.push_activity(Fit::Ok, "updater", msg.clone());
                self.state.set_toast(Fit::Ok, msg);
            }
            Err(e) => {
                self.state.settings_ui.update_log.push(e.clone());
                self.state.push_activity(Fit::Bad, "updater", e.clone());
                self.state.set_toast(Fit::Bad, e);
            }
        }
        cx.notify();
    }

    pub fn run_palette_action(&mut self, id: &str, cx: &mut Context<Self>) {
        self.state.close_palette();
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

    pub fn run_palette_target(&mut self, target: PaletteTarget, cx: &mut Context<Self>) {
        self.state.close_palette();
        self.state.palette_selected = 0;
        match target {
            PaletteTarget::ProjectFile(rel) => {
                if let Some(pdir) = self
                    .state
                    .projects_ui
                    .project
                    .as_ref()
                    .map(|p| PathBuf::from(&p.project_dir))
                {
                    crate::screens::projects_code::load_project_file_into_editor(
                        self,
                        pdir.as_path(),
                        &rel,
                    );
                    self.state.projects_ui.workspace_tab = WorkspaceTab::FilePreview;
                    self.state.projects_ui.release_studio_open = false;
                    self.state.set_mode(AppMode::Studio);
                    self.state.go_screen(ScreenId::Projects);
                }
            }
            PaletteTarget::EditorTab(idx) => {
                if idx < self.state.editor_ui.tabs.len() {
                    self.state.editor_ui.active_tab = idx;
                    self.state.editor_ui.disasm_lines.clear();
                    self.state.set_mode(AppMode::Studio);
                    self.state.go_screen(ScreenId::Editor);
                    crate::screens::editor::sync_form_name(self);
                }
            }
            PaletteTarget::LibraryFile(idx) => {
                if self
                    .state
                    .library_ui
                    .index
                    .as_ref()
                    .is_some_and(|l| idx < l.files.len())
                {
                    self.state.library_ui.selected_idx = Some(idx);
                    self.state.go_screen(ScreenId::Library);
                }
            }
            PaletteTarget::Screen(scr) => {
                match scr {
                    ScreenId::Projects | ScreenId::Editor | ScreenId::Tools => {
                        self.state.set_mode(AppMode::Studio);
                    }
                    ScreenId::Packs => {
                        self.state.set_mode(AppMode::Player);
                    }
                    _ => {}
                }
                self.state.go_screen(scr);
            }
            PaletteTarget::Command(id) => match id {
                "toggle-console" => self.state.toggle_drawer(),
                "toggle-sidebar" => self.state.sidebar_collapsed = !self.state.sidebar_collapsed,
                "open-release-studio" => {
                    if self.state.projects_ui.project.is_some() {
                        self.state.set_mode(AppMode::Studio);
                        self.state.go_screen(ScreenId::Projects);
                        self.state.projects_ui.release_studio_open = true;
                        self.state.projects_ui.export_target = "peanuts".to_string();
                        if matches!(self.state.active_drag, Some(ResizeDrag::Explorer { .. })) {
                            self.state.active_drag = None;
                        }
                    }
                }
                other => {
                    self.run_palette_action(other, cx);
                    return;
                }
            },
        }
        cx.notify();
    }

    fn handle_mouse_move(
        &mut self,
        ev: &MouseMoveEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(drag) = self.state.active_drag.clone() else {
            return;
        };
        let mx = f32::from(ev.position.x);
        let my = f32::from(ev.position.y);
        match drag {
            ResizeDrag::Inspector { start_x, start_w } => {
                self.state.inspector_width = (start_w - (mx - start_x)).clamp(240.0, 560.0);
            }
            ResizeDrag::Explorer { start_x, start_w } => {
                self.state.explorer_width = (start_w + (mx - start_x)).clamp(170.0, 440.0);
            }
            ResizeDrag::Drawer { start_y, start_h } => {
                self.state.drawer_height = (start_h - (my - start_y)).clamp(110.0, 520.0);
            }
            ResizeDrag::ScrollbarV {
                handle,
                start_mouse_y,
                start_scroll_y,
                max_y,
                travel,
            } => {
                let next_y = (start_scroll_y + ((my - start_mouse_y) / travel.max(1.0)) * max_y)
                    .clamp(0.0, max_y);
                let cur = handle.offset();
                handle.set_offset(gpui::point(cur.x, px(-next_y)));
            }
            ResizeDrag::ScrollbarH {
                handle,
                start_mouse_x,
                start_scroll_x,
                max_x,
                travel,
            } => {
                let next_x = (start_scroll_x + ((mx - start_mouse_x) / travel.max(1.0)) * max_x)
                    .clamp(0.0, max_x);
                let cur = handle.offset();
                handle.set_offset(gpui::point(px(-next_x), cur.y));
            }
        }
        cx.notify();
    }

    fn handle_mouse_up(
        &mut self,
        _ev: &MouseUpEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.state.active_drag.take().is_some() {
            cx.notify();
        }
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
            if self.state.palette_open {
                self.state.close_palette();
            } else {
                self.state.open_palette();
            }
            cx.notify();
            return;
        }

        if ctrl && key.eq_ignore_ascii_case("b") && matches!(self.state.stage, AppStage::Shell) {
            self.state.sidebar_collapsed = !self.state.sidebar_collapsed;
            cx.notify();
            return;
        }

        if ctrl && key.eq_ignore_ascii_case("j") && matches!(self.state.stage, AppStage::Shell) {
            self.state.toggle_drawer();
            cx.notify();
            return;
        }

        if ctrl && key.eq_ignore_ascii_case("s") {
            if self.state.screen == ScreenId::Editor {
                crate::screens::editor::save_active_tab(self, cx);
                cx.notify();
                return;
            }
            if self.state.screen == ScreenId::Projects
                && !self.state.projects_ui.release_studio_open
                && self.state.projects_ui.workspace_tab == WorkspaceTab::FilePreview
                && self.state.projects_ui.project.is_some()
            {
                crate::screens::projects_code::save_active_project_file(self, cx);
                cx.notify();
                return;
            }
        }

        if self.state.palette_open {
            match key {
                "escape" => {
                    self.state.close_palette();
                    cx.notify();
                }
                "backspace" => {
                    if ctrl {
                        self.state.palette_query.clear();
                    } else {
                        self.state.palette_query.pop();
                    }
                    self.state.palette_selected = 0;
                    self.state.reset_caret_blink();
                    cx.notify();
                }
                "up" => {
                    let count = self.state.palette_entries().len();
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
                    let count = self.state.palette_entries().len();
                    if count > 0 {
                        self.state.palette_selected = (self.state.palette_selected + 1) % count;
                        cx.notify();
                    }
                }
                "enter" => {
                    let entries = self.state.palette_entries();
                    if let Some(entry) = entries.get(self.state.palette_selected).cloned() {
                        self.run_palette_target(entry.target, cx);
                    }
                }
                _ if ctrl && key.eq_ignore_ascii_case("v") => {
                    if let Some(clip) = cx.read_from_clipboard().and_then(|c| c.text()) {
                        let clean: String = clip.chars().filter(|c| !c.is_control()).collect();
                        if !clean.is_empty() {
                            self.state.palette_query.push_str(&clean);
                            self.state.palette_selected = 0;
                            self.state.reset_caret_blink();
                            cx.notify();
                        }
                    }
                }
                _ => {
                    if let Some(ch) = &event.keystroke.key_char {
                        if !ctrl && !ch.chars().any(char::is_control) {
                            self.state.palette_query.push_str(ch);
                            self.state.palette_selected = 0;
                            self.state.reset_caret_blink();
                            cx.notify();
                        }
                    }
                }
            }
            return;
        }

        if key == "escape" {
            if self.state.active_dialog.is_some() {
                self.state.close_dialog();
                cx.notify();
                return;
            }
            if self.state.status_popover.is_some() {
                self.state.close_popover();
                cx.notify();
                return;
            }
            if self.state.active_input.is_some() {
                self.state.active_input = None;
                cx.notify();
                return;
            }
            if self.state.screen == ScreenId::Projects && self.state.projects_ui.release_studio_open
            {
                self.state.projects_ui.release_studio_open = false;
                cx.notify();
                return;
            }
        }

        let active_input = self.state.active_input;
        if let Some(field) = self.state.active_field_mut() {
            match field.handle_key_edit(event, cx) {
                crate::text_input::KeyOutcome::TextChanged => {
                    match active_input {
                        Some(crate::state::InputId::EditorSource) => {
                            if let Some(tab) = self
                                .state
                                .editor_ui
                                .tabs
                                .get_mut(self.state.editor_ui.active_tab)
                            {
                                tab.dirty = true;
                                tab.parsed = Some(mistel_runtime::editor::parse(&tab.source.value));
                                let (line, _) = tab.source.line_col();
                                crate::text_input::ensure_line_visible(
                                    &tab.source_vscroll,
                                    line,
                                    22.0,
                                );
                            }
                        }
                        Some(crate::state::InputId::ProjectsFileEditor) => {
                            self.state.projects_ui.file_dirty = true;
                            let (line, _) = self.state.projects_ui.file_editor.line_col();
                            crate::text_input::ensure_line_visible(
                                &self.state.projects_ui.file_editor_vscroll,
                                line,
                                22.0,
                            );
                        }
                        _ => {}
                    }
                    self.state.reset_caret_blink();
                    cx.notify();
                }
                crate::text_input::KeyOutcome::CursorMoved => {
                    match active_input {
                        Some(crate::state::InputId::EditorSource) => {
                            if let Some(tab) = self
                                .state
                                .editor_ui
                                .tabs
                                .get(self.state.editor_ui.active_tab)
                            {
                                let (line, _) = tab.source.line_col();
                                crate::text_input::ensure_line_visible(
                                    &tab.source_vscroll,
                                    line,
                                    22.0,
                                );
                            }
                        }
                        Some(crate::state::InputId::ProjectsFileEditor) => {
                            let (line, _) = self.state.projects_ui.file_editor.line_col();
                            crate::text_input::ensure_line_visible(
                                &self.state.projects_ui.file_editor_vscroll,
                                line,
                                22.0,
                            );
                        }
                        _ => {}
                    }
                    self.state.reset_caret_blink();
                    cx.notify();
                }
                crate::text_input::KeyOutcome::None => {}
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

    fn advance_closing_animations(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> ClosingFrames {
        let motion_mode = self.state.settings.motion;
        let mut need_frame = false;

        let dialog_t = if let Some((_, started)) = &self.state.closing_dialog {
            let (t, done) = motion::close_progress(*started, motion_mode);
            if done {
                self.state.closing_dialog = None;
                None
            } else {
                need_frame = true;
                Some(t)
            }
        } else {
            None
        };

        let popover_t = if let Some((_, started)) = &self.state.closing_popover {
            let (t, done) = motion::close_progress(*started, motion_mode);
            if done {
                self.state.closing_popover = None;
                None
            } else {
                need_frame = true;
                Some(t)
            }
        } else {
            None
        };

        let toast_t = if let Some((_, started)) = &self.state.closing_toast {
            let (t, done) = motion::close_progress(*started, motion_mode);
            if done {
                self.state.closing_toast = None;
                None
            } else {
                need_frame = true;
                Some(t)
            }
        } else {
            None
        };

        let palette_t = if let Some(started) = self.state.closing_palette {
            let (t, done) = motion::close_progress(started, motion_mode);
            if done {
                self.state.closing_palette = None;
                None
            } else {
                need_frame = true;
                Some(t)
            }
        } else {
            None
        };

        let drawer_t = if let Some(started) = self.state.closing_drawer {
            let (t, done) = motion::close_progress(started, motion_mode);
            if done {
                self.state.closing_drawer = None;
                None
            } else {
                need_frame = true;
                Some(t)
            }
        } else {
            None
        };

        if need_frame {
            let entity = cx.entity_id();
            window.on_next_frame(move |_, cx| cx.notify(entity));
        }

        ClosingFrames {
            dialog_t,
            popover_t,
            toast_t,
            palette_t,
            drawer_t,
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
                        .w(px(390.0))
                        .h(px(26.0))
                        .pl_2p5()
                        .pr_1()
                        .rounded(px(5.0))
                        .border_1()
                        .border_color(p.rule2)
                        .bg(p.wash)
                        .flex()
                        .flex_none()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .cursor_text()
                        .hover(|s| s.border_color(p.ink3).bg(p.paper))
                        .on_click(cx.listener(|this, _, window, cx| {
                            let focus = this.focus_handle.clone();
                            window.focus(&focus, cx);
                            this.state.open_palette();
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
                        .child(kbd_chip("Ctrl K", &self.state.fonts.mono, p)),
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

    pub fn render_status_bar(&mut self, p: &Palette, cx: &mut Context<Self>) -> Div {
        let active_dev_name = self.state.devices_ui.selected_serial.as_ref().map(|ser| {
            self.state
                .devices_ui
                .discovery
                .as_ref()
                .and_then(|d| d.devices.iter().find(|x| &x.serial == ser))
                .and_then(|d| d.model.clone())
                .unwrap_or_else(|| ser.clone())
        });
        let (dev_fit, dev_label) = if let Some(name) = active_dev_name {
            (Fit::Ok, name)
        } else if self.state.adb_path.is_some() {
            (Fit::Off, "No device".to_string())
        } else {
            (Fit::Warn, "ADB missing".to_string())
        };

        let key_label = match &self.state.active_signing_key {
            Some(kid) => {
                let name = self
                    .state
                    .settings_ui
                    .key_rows
                    .iter()
                    .find(|k| &k.info.key_id == kid)
                    .map(|k| k.info.name.clone())
                    .unwrap_or_else(|| kid.clone());
                format!("Key: {name}")
            }
            None => "Key: Unsigned".to_string(),
        };

        let (mid_fit, mid_label) = if self.state.projects_ui.project.is_some() {
            if self.state.watcher_active {
                (Fit::Ok, "Watching project".to_string())
            } else {
                (Fit::Off, "Watcher paused".to_string())
            }
        } else {
            let dumps = self.state.settings.dump_folders.len();
            (
                if dumps > 0 { Fit::Ok } else { Fit::Off },
                format!("Dumps: {dumps}"),
            )
        };

        let update_avail = matches!(
            self.state.update_result,
            Some(UpdateCheckResult::Available { .. })
        );
        let update_ready = self.state.settings_ui.downloaded_update_path.is_some();
        let log_count = self.state.activity_log.len();
        let active_pop = self.state.status_popover;
        let drawer_open = self.state.drawer_open;
        let hover_bg = p.wash;
        let active_bg = p.sel;

        let status_btn = |id: &'static str, active: bool, inner: gpui::AnyElement| {
            div()
                .id(id)
                .h_full()
                .px_2p5()
                .border_r_1()
                .border_color(p.bar_rule)
                .bg(if active { active_bg } else { p.bar_bg })
                .flex()
                .items_center()
                .cursor_pointer()
                .hover(move |s| s.bg(if active { active_bg } else { hover_bg }))
                .child(inner)
        };

        div()
            .w_full()
            .h(px(26.0))
            .flex_none()
            .border_t_1()
            .border_color(p.rule)
            .bg(p.bar_bg)
            .text_color(p.bar_text)
            .font_family(self.state.fonts.mono.clone())
            .text_xs()
            .flex()
            .items_center()
            .child(
                status_btn(
                    "sb-devices",
                    active_pop == Some(StatusPopover::Devices),
                    div()
                        .flex()
                        .items_center()
                        .gap_1p5()
                        .child(
                            div()
                                .size(px(7.0))
                                .rounded(px(4.0))
                                .bg(dev_fit.square_color(p)),
                        )
                        .child(dev_label)
                        .into_any_element(),
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.state.toggle_popover(StatusPopover::Devices);
                    cx.notify();
                })),
            )
            .child(
                status_btn(
                    "sb-signing-key",
                    active_pop == Some(StatusPopover::SigningKey),
                    div()
                        .flex()
                        .items_center()
                        .gap_1p5()
                        .child(icon(Icon::Key, 12.0, p.ink2))
                        .child(key_label)
                        .into_any_element(),
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.state.toggle_popover(StatusPopover::SigningKey);
                    cx.notify();
                })),
            )
            .child(
                status_btn(
                    "sb-dumps",
                    active_pop == Some(StatusPopover::Dumps),
                    div()
                        .flex()
                        .items_center()
                        .gap_1p5()
                        .child(
                            div()
                                .size(px(7.0))
                                .rounded(px(4.0))
                                .bg(mid_fit.square_color(p)),
                        )
                        .child(mid_label)
                        .into_any_element(),
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.state.toggle_popover(StatusPopover::Dumps);
                    cx.notify();
                })),
            )
            .child(
                status_btn(
                    "sb-console",
                    drawer_open,
                    div()
                        .flex()
                        .items_center()
                        .gap_1p5()
                        .child(icon(
                            Icon::PanelBottom,
                            12.0,
                            if drawer_open { p.ink } else { p.ink2 },
                        ))
                        .child(format!("Console ({log_count})"))
                        .into_any_element(),
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.state.toggle_drawer();
                    this.state.close_popover();
                    cx.notify();
                })),
            )
            .child(div().flex_1())
            .child(
                div()
                    .id("sb-version")
                    .h_full()
                    .px_3()
                    .border_l_1()
                    .border_color(p.bar_rule)
                    .bg(if active_pop == Some(StatusPopover::Version) {
                        active_bg
                    } else {
                        p.bar_bg
                    })
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .cursor_pointer()
                    .hover(move |s| s.bg(hover_bg))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.state.toggle_popover(StatusPopover::Version);
                        cx.notify();
                    }))
                    .when(update_avail, |d| {
                        d.child(div().size(px(7.0)).rounded(px(4.0)).bg(p.cell_ok))
                    })
                    .child(if update_ready {
                        format!("v{}, update ready", env!("CARGO_PKG_VERSION"))
                    } else {
                        format!("v{}", env!("CARGO_PKG_VERSION"))
                    }),
            )
    }

    fn has_unsaved_work(&self) -> bool {
        self.state.projects_ui.file_dirty || self.state.editor_ui.tabs.iter().any(|t| t.dirty)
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

#[derive(Default)]
pub struct ClosingFrames {
    pub dialog_t: Option<f32>,
    pub popover_t: Option<f32>,
    pub toast_t: Option<f32>,
    pub palette_t: Option<f32>,
    pub drawer_t: Option<f32>,
}

impl Render for MistelApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        crate::text_input::set_caret_blink_visible(self.state.caret_visible());
        let p = self.palette(window);
        let morph_t = self.advance_morph(window, cx);
        let closing = self.advance_closing_animations(window, cx);
        let win_width = f32::from(window.viewport_size().width).max(900.0);
        let setup_w = (win_width * 0.38).clamp(280.0, 440.0);

        let in_shell = matches!(self.state.stage, AppStage::Shell);

        let main_row = if in_shell {
            self.render_shell(closing.drawer_t, window, cx)
        } else {
            self.render_setup(&p, morph_t, setup_w, window, cx)
        };

        let mut root = div()
            .id("mistel-root")
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(Self::handle_key_down))
            .on_mouse_move(cx.listener(Self::handle_mouse_move))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::handle_mouse_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::handle_mouse_up))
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
            root = root.child(self.render_status_bar(&p, cx));
        }

        if in_shell && (self.state.status_popover.is_some() || closing.popover_t.is_some()) {
            root = root.child(self.render_status_popover(&p, closing.popover_t, cx));
        }

        if in_shell && (self.state.palette_open || closing.palette_t.is_some()) {
            root = root.child(self.render_command_palette(&p, closing.palette_t, cx));
        }

        if self.state.active_dialog.is_some() || closing.dialog_t.is_some() {
            root = root.child(self.render_active_dialog(&p, closing.dialog_t, cx));
        }

        if let Some(toast) = self.state.toast.clone() {
            let banner = toast_banner(
                toast.gen,
                toast.kind,
                &toast.message,
                None,
                &p,
                self.state.settings.motion,
                cx.listener(|this, _, _, cx| {
                    this.state.dismiss_toast();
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
        } else if let (Some((toast, _)), Some(ct)) = (&self.state.closing_toast, closing.toast_t) {
            let banner = toast_banner(
                toast.gen,
                toast.kind,
                &toast.message,
                Some(ct),
                &p,
                self.state.settings.motion,
                |_, _, _| {},
            );
            root = root.child(
                div()
                    .absolute()
                    .right_4()
                    .bottom(px(if in_shell { 38.0 } else { 18.0 }))
                    .child(banner),
            );
        }

        let need_editor_measure = in_shell
            && f32::from(window.viewport_size().height) > 60.0
            && match self.state.screen {
                ScreenId::Projects
                    if self.state.projects_ui.project.is_some()
                        && !self.state.projects_ui.release_studio_open
                        && self.state.projects_ui.workspace_tab == WorkspaceTab::FilePreview
                        && self.state.projects_ui.file_editor.line_count() > 1 =>
                {
                    f32::from(
                        self.state
                            .projects_ui
                            .file_editor_vscroll
                            .bounds()
                            .size
                            .height,
                    ) < 1.0
                }
                ScreenId::Editor if !self.state.editor_ui.form_mode => self
                    .state
                    .editor_ui
                    .tabs
                    .get(self.state.editor_ui.active_tab)
                    .is_some_and(|t| {
                        t.source.line_count() > 1
                            && f32::from(t.source_vscroll.bounds().size.height) < 1.0
                    }),
                _ => false,
            };
        if need_editor_measure {
            let entity = cx.entity_id();
            window.on_next_frame(move |_, cx| cx.notify(entity));
        }

        let _ = mistel_mark;

        root
    }
}

/// Folder of the installed Mistel this process runs from, where an update installs in place (`None` for portable
/// and Linux copies, which keep the manual installer).
pub fn in_place_install_dir() -> Option<std::path::PathBuf> {
    std::env::current_exe()
        .ok()
        .and_then(|exe| updater::installed_dir(&exe))
}

/// Label of the button that applies a downloaded update.
pub fn update_restart_label() -> &'static str {
    if in_place_install_dir().is_some() {
        "Restart to Update"
    } else {
        "Open Installer"
    }
}
