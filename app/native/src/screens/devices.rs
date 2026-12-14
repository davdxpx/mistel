use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

use gpui::{div, prelude::*, px, AnyElement, Context, Div, SharedString, Stateful, Window};
use mistel_core::library::FitState;
use mistel_runtime::device::adb::{Link, Program, Reach};
use mistel_runtime::device::{
    self, install as adb_install, CopyState, Device, Discovery, Seen, SourceRef, StateRequest,
    Target, TestState,
};

use crate::app::MistelApp;
use crate::components::{
    btn_icon, btn_icon_spin, inspector_shell, kv_row, list_row, page_head, resize_handle_v,
    row_line_icon, rule_box, section_head_icon, state_badge, table_head, tag_chip, BtnVariant, Fit,
};
use crate::icons::{icon, Icon};
use crate::motion;
use crate::state::{InputId, ResizeDrag};
use crate::text_input::render_text_field;
use crate::theme::{DensityMetrics, Palette};

static INSPECTED_SOURCE: OnceLock<Mutex<Option<SourceRef>>> = OnceLock::new();

fn inspected_source() -> Option<SourceRef> {
    INSPECTED_SOURCE
        .get_or_init(|| Mutex::new(None))
        .lock()
        .ok()
        .and_then(|g| g.clone())
}

fn set_inspected_source(source: Option<SourceRef>) {
    if let Ok(mut guard) = INSPECTED_SOURCE.get_or_init(|| Mutex::new(None)).lock() {
        *guard = source;
    }
}

fn focus_input(
    cx: &Context<MistelApp>,
    id: InputId,
) -> impl Fn(&mut Window, &mut gpui::App) + 'static {
    let entity = cx.entity().downgrade();
    move |window, cx| {
        let _ = entity.update(cx, |this, cx| {
            let focus = this.focus_handle.clone();
            window.focus(&focus, cx);
            this.state.active_input = Some(id);
            cx.notify();
        });
    }
}

fn active_adb(app: &MistelApp) -> Option<(PathBuf, bool)> {
    let status = &app.state.devices_ui.adb_status;
    if status.found {
        status
            .path
            .as_ref()
            .map(|p| (PathBuf::from(p), status.managed))
    } else {
        app.state
            .adb_path
            .as_ref()
            .map(|p| (PathBuf::from(p), status.managed))
    }
}

fn selected_device(app: &MistelApp) -> Option<(usize, Device)> {
    let disc = app.state.devices_ui.discovery.as_ref()?;
    let sel = app.state.devices_ui.selected_serial.as_deref()?;
    disc.devices
        .iter()
        .enumerate()
        .find(|(_, d)| d.serial == sel)
        .map(|(i, d)| (i, d.clone()))
}

fn device_target(dev: &Device) -> Option<Target> {
    if dev.reach != Reach::Ready {
        return None;
    }
    let pkg = dev.peanuts.iter().find(|p| p.usable)?;
    Some(Target {
        serial: dev.serial.clone(),
        package: pkg.package.clone(),
        clock_skew: dev.clock_skew,
    })
}

fn selected_library_source(app: &MistelApp) -> Option<(String, SourceRef)> {
    let idx = app.state.library_ui.index.as_ref()?;
    let sel = app.state.library_ui.selected_idx?;
    let entry = idx.files.get(sel)?;
    if entry.error.is_some() {
        return None;
    }
    let label = if !entry.name.is_empty() {
        entry.name.clone()
    } else {
        entry
            .path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "Selected cheat".to_string())
    };
    Some((
        label,
        SourceRef {
            path: entry.path.clone(),
            in_pack: entry.in_pack.clone(),
        },
    ))
}

fn apply_discovery(app: &mut MistelApp, disc: Discovery) {
    if let Some(err) = &disc.adb.error {
        app.state.devices_ui.last_error = Some(err.clone());
    }
    let still_present = app
        .state
        .devices_ui
        .selected_serial
        .as_ref()
        .is_some_and(|s| disc.devices.iter().any(|d| &d.serial == s));
    if !still_present {
        app.state.devices_ui.selected_serial = disc.devices.first().map(|d| d.serial.clone());
        app.state.devices_ui.device_state = None;
    }
    app.state.devices_ui.discovery = Some(disc);
}

fn require_adb(app: &mut MistelApp, cx: &mut Context<MistelApp>) -> Option<(PathBuf, bool)> {
    if app.state.devices_ui.busy {
        return None;
    }
    match active_adb(app) {
        Some(pair) => Some(pair),
        None => {
            let msg = "ADB is not available. Install managed ADB or configure a path.".to_string();
            app.state.devices_ui.last_error = Some(msg.clone());
            app.state.set_toast(Fit::Warn, msg);
            cx.notify();
            None
        }
    }
}

pub fn run_discover(app: &mut MistelApp, cx: &mut Context<MistelApp>) {
    let Some((adb_path, managed)) = require_adb(app, cx) else {
        return;
    };
    app.state.devices_ui.busy = true;
    app.state.devices_ui.last_error = None;
    cx.notify();

    cx.spawn(async move |this, cx| {
        let disc = cx
            .background_executor()
            .spawn(async move {
                let prog = Program(adb_path.clone());
                device::discover_with(&prog, &adb_path, managed, &Seen::default())
            })
            .await;

        let _ = this.update(cx, |app, cx| {
            app.state.devices_ui.busy = false;
            let err = disc.adb.error.clone();
            let dev_count = disc.devices.len();
            let mdns_count = disc.found.len();
            apply_discovery(app, disc);
            if let Some(msg) = err {
                app.state
                    .set_toast(Fit::Bad, format!("ADB discovery error: {msg}"));
            } else {
                app.state.set_toast(
                    Fit::Ok,
                    format!("Found {dev_count} device(s), {mdns_count} wireless service(s)."),
                );
            }
            cx.notify();
        });
    })
    .detach();
}

fn run_restart_server(app: &mut MistelApp, cx: &mut Context<MistelApp>) {
    let Some((adb_path, managed)) = require_adb(app, cx) else {
        return;
    };
    app.state.devices_ui.busy = true;
    app.state.devices_ui.last_error = None;
    cx.notify();

    cx.spawn(async move |this, cx| {
        let res = cx
            .background_executor()
            .spawn(async move {
                let prog = Program(adb_path.clone());
                device::restart_server(&prog, &adb_path, managed, &Seen::default())
            })
            .await;

        let _ = this.update(cx, |app, cx| {
            app.state.devices_ui.busy = false;
            match res {
                Ok(disc) => {
                    let count = disc.devices.len();
                    apply_discovery(app, disc);
                    app.state.set_toast(
                        Fit::Ok,
                        format!("ADB server restarted ({count} device(s))."),
                    );
                }
                Err(e) => {
                    app.state.devices_ui.last_error = Some(e.clone());
                    app.state
                        .set_toast(Fit::Bad, format!("Restart ADB server failed: {e}"));
                }
            }
            cx.notify();
        });
    })
    .detach();
}

fn run_uninstall_managed(app: &mut MistelApp, cx: &mut Context<MistelApp>) {
    if app.state.devices_ui.busy || app.state.devices_ui.installing_adb {
        return;
    }
    app.state.devices_ui.busy = true;
    app.state.devices_ui.last_error = None;
    cx.notify();

    let data_dir = app.state.paths.data_dir.clone();
    cx.spawn(async move |this, cx| {
        let res = cx
            .background_executor()
            .spawn(async move { adb_install::uninstall_managed(&data_dir) })
            .await;

        let _ = this.update(cx, |app, cx| {
            app.state.devices_ui.busy = false;
            app.state.refresh_environment();
            match res {
                Ok(()) => {
                    if !app.state.devices_ui.adb_status.found {
                        app.state.devices_ui.discovery = None;
                        app.state.devices_ui.selected_serial = None;
                        app.state.devices_ui.device_state = None;
                    }
                    app.state
                        .set_toast(Fit::Ok, "Removed managed ADB platform-tools.");
                }
                Err(e) => {
                    app.state.devices_ui.last_error = Some(e.clone());
                    app.state
                        .set_toast(Fit::Bad, format!("Could not remove managed ADB: {e}"));
                }
            }
            cx.notify();
        });
    })
    .detach();
}

fn run_connect(app: &mut MistelApp, address: String, cx: &mut Context<MistelApp>) {
    let addr = address.trim().to_string();
    if addr.is_empty() {
        app.state
            .set_toast(Fit::Warn, "Enter a host:port wireless ADB address.");
        cx.notify();
        return;
    }
    let Some((adb_path, managed)) = require_adb(app, cx) else {
        return;
    };
    app.state.devices_ui.busy = true;
    app.state.devices_ui.last_error = None;
    cx.notify();

    cx.spawn(async move |this, cx| {
        let res = cx
            .background_executor()
            .spawn(async move {
                let prog = Program(adb_path.clone());
                let msg = device::connect(&prog, &addr)?;
                let disc = device::discover_with(&prog, &adb_path, managed, &Seen::default());
                Ok::<_, String>((msg, disc))
            })
            .await;

        let _ = this.update(cx, |app, cx| {
            app.state.devices_ui.busy = false;
            match res {
                Ok((msg, disc)) => {
                    apply_discovery(app, disc);
                    app.state.set_toast(Fit::Ok, msg);
                }
                Err(e) => {
                    app.state.devices_ui.last_error = Some(e.clone());
                    app.state
                        .set_toast(Fit::Bad, format!("Wireless connect failed: {e}"));
                }
            }
            cx.notify();
        });
    })
    .detach();
}

fn run_pair(app: &mut MistelApp, address: String, code: String, cx: &mut Context<MistelApp>) {
    let addr = address.trim().to_string();
    let pair_code = code.trim().to_string();
    if addr.is_empty() || pair_code.is_empty() {
        app.state.set_toast(
            Fit::Warn,
            "Enter both host:port and the 6-digit pairing code.",
        );
        cx.notify();
        return;
    }
    let Some((adb_path, managed)) = require_adb(app, cx) else {
        return;
    };
    app.state.devices_ui.busy = true;
    app.state.devices_ui.last_error = None;
    cx.notify();

    cx.spawn(async move |this, cx| {
        let res = cx
            .background_executor()
            .spawn(async move {
                let prog = Program(adb_path.clone());
                let outcome = device::pair(&prog, &addr, &pair_code)?;
                let disc = device::discover_with(&prog, &adb_path, managed, &Seen::default());
                Ok::<_, String>((outcome, disc))
            })
            .await;

        let _ = this.update(cx, |app, cx| {
            app.state.devices_ui.busy = false;
            match res {
                Ok((outcome, disc)) => {
                    apply_discovery(app, disc);
                    app.state.devices_ui.pair_code.set_value("");
                    if let Some(conn_addr) = &outcome.address {
                        app.state.devices_ui.address.set_value(conn_addr);
                    }
                    let fit = if outcome.connected {
                        Fit::Ok
                    } else {
                        Fit::Warn
                    };
                    app.state.set_toast(fit, outcome.message);
                }
                Err(e) => {
                    app.state.devices_ui.last_error = Some(e.clone());
                    app.state
                        .set_toast(Fit::Bad, format!("Pairing failed: {e}"));
                }
            }
            cx.notify();
        });
    })
    .detach();
}

fn run_enable_wifi(app: &mut MistelApp, serial: String, cx: &mut Context<MistelApp>) {
    let Some((adb_path, managed)) = require_adb(app, cx) else {
        return;
    };
    app.state.devices_ui.busy = true;
    app.state.devices_ui.last_error = None;
    cx.notify();

    cx.spawn(async move |this, cx| {
        let res = cx
            .background_executor()
            .spawn(async move {
                let prog = Program(adb_path.clone());
                let addr = device::enable_wifi(&prog, &serial)?;
                let disc = device::discover_with(&prog, &adb_path, managed, &Seen::default());
                Ok::<_, String>((addr, disc))
            })
            .await;

        let _ = this.update(cx, |app, cx| {
            app.state.devices_ui.busy = false;
            match res {
                Ok((addr, disc)) => {
                    app.state.devices_ui.address.set_value(&addr);
                    apply_discovery(app, disc);
                    app.state
                        .set_toast(Fit::Ok, format!("Wi-Fi ADB enabled at {addr}."));
                }
                Err(e) => {
                    app.state.devices_ui.last_error = Some(e.clone());
                    app.state
                        .set_toast(Fit::Bad, format!("Enable Wi-Fi failed: {e}"));
                }
            }
            cx.notify();
        });
    })
    .detach();
}

fn run_reconnect_offline(app: &mut MistelApp, cx: &mut Context<MistelApp>) {
    let Some((adb_path, managed)) = require_adb(app, cx) else {
        return;
    };
    app.state.devices_ui.busy = true;
    app.state.devices_ui.last_error = None;
    cx.notify();

    cx.spawn(async move |this, cx| {
        let res = cx
            .background_executor()
            .spawn(async move {
                let prog = Program(adb_path.clone());
                device::reconnect_offline(&prog, &adb_path, managed, &Seen::default())
            })
            .await;

        let _ = this.update(cx, |app, cx| {
            app.state.devices_ui.busy = false;
            match res {
                Ok(disc) => {
                    apply_discovery(app, disc);
                    app.state
                        .set_toast(Fit::Ok, "Requested ADB reconnect for offline devices.");
                }
                Err(e) => {
                    app.state.devices_ui.last_error = Some(e.clone());
                    app.state
                        .set_toast(Fit::Bad, format!("Reconnect failed: {e}"));
                }
            }
            cx.notify();
        });
    })
    .detach();
}

fn run_disconnect(app: &mut MistelApp, serial: String, cx: &mut Context<MistelApp>) {
    let Some((adb_path, managed)) = require_adb(app, cx) else {
        return;
    };
    app.state.devices_ui.busy = true;
    app.state.devices_ui.last_error = None;
    cx.notify();

    cx.spawn(async move |this, cx| {
        let res = cx
            .background_executor()
            .spawn(async move {
                let prog = Program(adb_path.clone());
                device::disconnect(&prog, &adb_path, managed, &Seen::default(), &serial)
            })
            .await;

        let _ = this.update(cx, |app, cx| {
            app.state.devices_ui.busy = false;
            match res {
                Ok(disc) => {
                    apply_discovery(app, disc);
                    app.state
                        .set_toast(Fit::Ok, "Disconnected wireless target.");
                }
                Err(e) => {
                    app.state.devices_ui.last_error = Some(e.clone());
                    app.state
                        .set_toast(Fit::Bad, format!("Disconnect failed: {e}"));
                }
            }
            cx.notify();
        });
    })
    .detach();
}

fn game_filter_from_ui(app: &MistelApp) -> Option<String> {
    let trimmed = app.state.devices_ui.push_title.value.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

fn run_inspect(app: &mut MistelApp, source: SourceRef, cx: &mut Context<MistelApp>) {
    let Some((_, dev)) = selected_device(app) else {
        app.state.set_toast(Fit::Warn, "Select a device first.");
        cx.notify();
        return;
    };
    let Some(target) = device_target(&dev) else {
        app.state.set_toast(
            Fit::Warn,
            "Device must be ready with a Peanuts Native test or developer build.",
        );
        cx.notify();
        return;
    };
    let Some((adb_path, _)) = require_adb(app, cx) else {
        return;
    };

    set_inspected_source(Some(source.clone()));
    let req = StateRequest {
        target,
        source,
        game: game_filter_from_ui(app),
    };
    app.state.devices_ui.busy = true;
    app.state.devices_ui.last_error = None;
    cx.notify();

    cx.spawn(async move |this, cx| {
        let res = cx
            .background_executor()
            .spawn(async move {
                let prog = Program(adb_path);
                let loaded = device::load(&req.source)?;
                device::state(&prog, &req, &loaded)
            })
            .await;

        let _ = this.update(cx, |app, cx| {
            app.state.devices_ui.busy = false;
            match res {
                Ok(ts) => {
                    let msg = format!(
                        "Inspected {} ({}/{} fit).",
                        ts.file.label, ts.fits, ts.total
                    );
                    app.state.devices_ui.device_state = Some(ts);
                    app.state.set_toast(Fit::Ok, msg);
                }
                Err(e) => {
                    app.state.devices_ui.last_error = Some(e.clone());
                    app.state
                        .set_toast(Fit::Bad, format!("Inspect failed: {e}"));
                }
            }
            cx.notify();
        });
    })
    .detach();
}

fn run_push(app: &mut MistelApp, replace_newer: bool, cx: &mut Context<MistelApp>) {
    let Some((_, dev)) = selected_device(app) else {
        app.state.set_toast(Fit::Warn, "Select a device first.");
        cx.notify();
        return;
    };
    let Some(target) = device_target(&dev) else {
        app.state.set_toast(
            Fit::Warn,
            "Device must be ready with a Peanuts Native test or developer build.",
        );
        cx.notify();
        return;
    };
    let Some(source) = inspected_source().or_else(|| selected_library_source(app).map(|(_, s)| s))
    else {
        app.state.set_toast(
            Fit::Warn,
            "Inspect a .mncf/.mncp file or select a library entry first.",
        );
        cx.notify();
        return;
    };
    let Some((adb_path, _)) = require_adb(app, cx) else {
        return;
    };

    set_inspected_source(Some(source.clone()));
    let req = StateRequest {
        target,
        source,
        game: game_filter_from_ui(app),
    };
    app.state.devices_ui.busy = true;
    app.state.devices_ui.last_error = None;
    cx.notify();

    cx.spawn(async move |this, cx| {
        let res = cx
            .background_executor()
            .spawn(async move {
                let prog = Program(adb_path);
                let loaded = device::load(&req.source)?;
                let count = device::push(&prog, &req, &loaded, replace_newer)?;
                let refreshed = device::state(&prog, &req, &loaded).ok();
                Ok::<_, String>((loaded.label, count, refreshed))
            })
            .await;

        let _ = this.update(cx, |app, cx| {
            app.state.devices_ui.busy = false;
            match res {
                Ok((label, count, refreshed)) => {
                    if let Some(ts) = refreshed {
                        app.state.devices_ui.device_state = Some(ts);
                    }
                    app.state.set_toast(
                        Fit::Ok,
                        format!("Pushed {count} build file(s) from {label}."),
                    );
                }
                Err(e) => {
                    app.state.devices_ui.last_error = Some(e.clone());
                    app.state.set_toast(Fit::Bad, format!("Push failed: {e}"));
                }
            }
            cx.notify();
        });
    })
    .detach();
}

fn reach_badge(dev: &Device) -> (Fit, String) {
    match dev.reach {
        Reach::Ready => (Fit::Ok, "Ready".to_string()),
        Reach::Offline => (Fit::Warn, "Offline".to_string()),
        Reach::Unauthorized => (Fit::Warn, "Unauthorized".to_string()),
        Reach::NoPermissions => (Fit::Bad, "No perms".to_string()),
        Reach::Other => (
            Fit::Bad,
            if dev.state.is_empty() {
                "Other".to_string()
            } else {
                dev.state.clone()
            },
        ),
    }
}

fn link_label(link: Link) -> &'static str {
    match link {
        Link::Usb => "USB",
        Link::Network => "Wi-Fi",
        Link::Emulator => "Emulator",
    }
}

fn device_display_name(dev: &Device) -> String {
    match (dev.maker.as_deref(), dev.model.as_deref()) {
        (Some(mk), Some(md))
            if !md
                .to_ascii_lowercase()
                .starts_with(&mk.to_ascii_lowercase()) =>
        {
            format!("{mk} {md}")
        }
        (_, Some(md)) => md.to_string(),
        (Some(mk), None) => mk.to_string(),
        (None, None) => dev.serial.clone(),
    }
}

fn peanuts_summary(dev: &Device) -> (Fit, String) {
    if let Some(pkg) = dev.peanuts.iter().find(|p| p.usable) {
        let ver = pkg
            .version
            .as_deref()
            .map(|v| format!(" ({v})"))
            .unwrap_or_default();
        let kind = if pkg.package.contains(".test.") {
            "Test build"
        } else {
            "Dev build"
        };
        return (Fit::Ok, format!("{kind}{ver}"));
    }
    if !dev.peanuts.is_empty() {
        return (Fit::Warn, "Release only".to_string());
    }
    if dev.reach == Reach::Ready {
        (Fit::Off, "Not installed".to_string())
    } else {
        (Fit::Off, "-".to_string())
    }
}

fn copy_state_badge(copy: CopyState) -> (Fit, &'static str) {
    match copy {
        CopyState::Same => (Fit::Ok, "In sync"),
        CopyState::Older => (Fit::Warn, "Older on device"),
        CopyState::Newer => (Fit::Warn, "Newer on device"),
        CopyState::Missing => (Fit::Off, "Not pushed"),
    }
}

fn fit_state_badge(fit: FitState) -> (Fit, &'static str) {
    match fit {
        FitState::Fits => (Fit::Ok, "Fits"),
        FitState::NeedsPort => (Fit::Warn, "Needs port"),
        FitState::StaysOff => (Fit::Bad, "Stays off"),
        FitState::NotThere => (Fit::Off, "Not there"),
    }
}

fn render_adb_status_bar(app: &MistelApp, p: &Palette, mono: &SharedString) -> Div {
    let status = &app.state.devices_ui.adb_status;
    let version = app
        .state
        .devices_ui
        .discovery
        .as_ref()
        .and_then(|d| d.adb.version.clone());

    let (fit, status_word, kind_chip) = if !status.found {
        (Fit::Bad, "ADB missing", "missing")
    } else if status.managed {
        (Fit::Ok, "Managed ADB", "managed")
    } else {
        (Fit::Ok, "System ADB", "system")
    };

    let path_text = status
        .path
        .clone()
        .unwrap_or_else(|| "No adb executable located".to_string());

    let mut bar = div()
        .w_full()
        .px_6()
        .py_2p5()
        .border_b_1()
        .border_color(p.rule)
        .bg(p.wash)
        .flex()
        .flex_col()
        .gap_1p5()
        .child(
            div()
                .w_full()
                .flex()
                .items_center()
                .justify_between()
                .gap_3()
                .child(
                    div()
                        .min_w_0()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(state_badge(fit, status_word, p))
                        .child(tag_chip(kind_chip, mono, p))
                        .when_some(version, |d, v| d.child(tag_chip(format!("v{v}"), mono, p)))
                        .child(
                            div()
                                .min_w_0()
                                .font_family(mono.clone())
                                .text_xs()
                                .text_color(p.ink2)
                                .truncate()
                                .child(path_text),
                        ),
                )
                .when(app.state.devices_ui.installing_adb, |d| {
                    d.child(state_badge(Fit::Warn, "Installing platform-tools...", p))
                }),
        );

    if !status.looked.is_empty() {
        let preview = if status.looked.len() > 4 {
            format!(
                "Searched ({}): {} (+{} more)",
                status.looked.len(),
                status.looked[..4].join(" | "),
                status.looked.len() - 4
            )
        } else {
            format!("Searched: {}", status.looked.join(" | "))
        };
        bar = bar.child(
            div()
                .font_family(mono.clone())
                .text_xs()
                .text_color(p.ink3)
                .child(preview),
        );
    }

    bar
}

fn render_wireless_bar(
    app: &MistelApp,
    p: &Palette,
    dm: &DensityMetrics,
    mono: &SharedString,
    cx: &mut Context<MistelApp>,
) -> Div {
    let busy = app.state.devices_ui.busy;
    let has_adb = active_adb(app).is_some();
    let active_input = app.state.active_input;
    let mdns: Vec<mistel_runtime::device::adb::Found> = app
        .state
        .devices_ui
        .discovery
        .as_ref()
        .map(|d| d.found.clone())
        .unwrap_or_default();

    let mut box_el = rule_box(p).p_3().gap_2p5().child(
        div()
            .flex()
            .items_center()
            .justify_between()
            .gap_3()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(icon(Icon::Link, 14.0, p.ink2))
                    .child(
                        div()
                            .text_xs()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(p.ink2)
                            .child("WIRELESS ADB"),
                    ),
            )
            .child(tag_chip(format!("{} mDNS", mdns.len()), mono, p)),
    );

    box_el = box_el.child(
        div()
            .w_full()
            .flex()
            .items_center()
            .gap_2()
            .child(div().flex_1().min_w(px(180.0)).child(render_text_field(
                "devices-address",
                &app.state.devices_ui.address,
                active_input == Some(InputId::DevicesAddress),
                Some(mono),
                None,
                p,
                focus_input(cx, InputId::DevicesAddress),
            )))
            .child(div().w(px(180.0)).flex_none().child(render_text_field(
                "devices-pair-code",
                &app.state.devices_ui.pair_code,
                active_input == Some(InputId::DevicesPairCode),
                Some(mono),
                None,
                p,
                focus_input(cx, InputId::DevicesPairCode),
            )))
            .child(btn_icon(
                "devices-connect",
                Some(Icon::Link),
                "Connect",
                BtnVariant::Secondary,
                None,
                busy || !has_adb,
                p,
                dm,
                mono,
                cx.listener(|this, _, _, cx| {
                    let addr = this.state.devices_ui.address.value.clone();
                    run_connect(this, addr, cx);
                }),
            ))
            .child(btn_icon(
                "devices-pair",
                Some(Icon::Key),
                "Pair",
                BtnVariant::Primary,
                None,
                busy || !has_adb,
                p,
                dm,
                mono,
                cx.listener(|this, _, _, cx| {
                    let addr = this.state.devices_ui.address.value.clone();
                    let code = this.state.devices_ui.pair_code.value.clone();
                    run_pair(this, addr, code, cx);
                }),
            )),
    );

    if !mdns.is_empty() {
        let mut mdns_list = rule_box(p);
        for (idx, svc) in mdns.into_iter().enumerate() {
            let svc_addr = svc.address.clone();
            let is_pairing = svc.pairing;
            let action_label = if is_pairing { "Pair" } else { "Connect" };
            let action_icon = if is_pairing { Icon::Key } else { Icon::Link };

            mdns_list = mdns_list.child(row_line_icon(
                Some(action_icon),
                format!(
                    "{} ({})",
                    svc.name,
                    if is_pairing { "pairing" } else { "connect" }
                ),
                svc.address,
                btn_icon(
                    ("devices-mdns-act", idx),
                    Some(action_icon),
                    action_label,
                    BtnVariant::Secondary,
                    None,
                    busy || !has_adb,
                    p,
                    dm,
                    mono,
                    cx.listener(move |this, _, window, cx| {
                        this.state.devices_ui.address.set_value(&svc_addr);
                        if is_pairing {
                            let code = this.state.devices_ui.pair_code.value.trim().to_string();
                            if code.is_empty() {
                                let focus = this.focus_handle.clone();
                                window.focus(&focus, cx);
                                this.state.active_input = Some(InputId::DevicesPairCode);
                                this.state.set_toast(
                                    Fit::Warn,
                                    "Enter the 6-digit pairing code, then click Pair.",
                                );
                                cx.notify();
                            } else {
                                run_pair(this, svc_addr.clone(), code, cx);
                            }
                        } else {
                            run_connect(this, svc_addr.clone(), cx);
                        }
                    }),
                )
                .into_any_element(),
                p,
                dm,
            ));
        }
        box_el = box_el.child(mdns_list);
    }

    div()
        .w_full()
        .px_6()
        .py_3()
        .border_b_1()
        .border_color(p.rule)
        .child(box_el)
}

fn render_device_list(
    app: &MistelApp,
    p: &Palette,
    dm: &DensityMetrics,
    mono: &SharedString,
    cx: &mut Context<MistelApp>,
) -> Stateful<Div> {
    let busy = app.state.devices_ui.busy;
    let has_adb = active_adb(app).is_some();
    let selected_serial = app.state.devices_ui.selected_serial.clone();

    let mut scroll = div()
        .id("devices-list-scroll")
        .flex_1()
        .min_h_0()
        .w_full()
        .overflow_y_scroll()
        .flex()
        .flex_col();

    if selected_serial.is_none() {
        if let Some(err) = &app.state.devices_ui.last_error {
            scroll = scroll.child(
                div()
                    .mx_6()
                    .mt_3()
                    .p_3()
                    .rounded(px(5.0))
                    .border_1()
                    .border_color(p.bad_line)
                    .bg(p.bad_bg)
                    .text_xs()
                    .text_color(p.bad)
                    .child(err.clone()),
            );
        }
    }

    let Some(disc) = &app.state.devices_ui.discovery else {
        let msg = if has_adb {
            "Click Refresh Devices to discover USB and wireless ADB targets."
        } else {
            "ADB not found. Click Install Managed ADB above or configure an ADB path in Settings."
        };
        return scroll.child(div().px_6().py_8().text_sm().text_color(p.ink3).child(msg));
    };

    if disc.devices.is_empty() {
        return scroll.child(
            div()
                .px_6()
                .py_8()
                .text_sm()
                .text_color(p.ink3)
                .child("No ADB devices connected. Plug in a USB device or pair over Wi-Fi."),
        );
    }

    for (idx, dev) in disc.devices.iter().enumerate() {
        let serial = dev.serial.clone();
        let is_selected = selected_serial.as_deref() == Some(serial.as_str());
        let (reach_fit, reach_text) = reach_badge(dev);
        let (peanuts_fit, peanuts_text) = peanuts_summary(dev);
        let model_title = device_display_name(dev);
        let android_sub = dev
            .android
            .as_deref()
            .map(|a| format!("Android {a}"))
            .unwrap_or_else(|| "-".to_string());

        let mut actions = div()
            .w(px(230.0))
            .flex_none()
            .flex()
            .items_center()
            .justify_end()
            .gap_1p5();

        if dev.link == Link::Usb && dev.reach == Reach::Ready {
            let s = serial.clone();
            actions = actions.child(btn_icon(
                ("devices-wifi", idx),
                Some(Icon::Link),
                "Enable Wi-Fi",
                BtnVariant::Secondary,
                None,
                busy,
                p,
                dm,
                mono,
                cx.listener(move |this, _, _, cx| {
                    run_enable_wifi(this, s.clone(), cx);
                }),
            ));
        }

        if dev.reach == Reach::Offline {
            actions = actions.child(btn_icon(
                ("devices-reconn", idx),
                Some(Icon::Refresh),
                "Reconnect",
                BtnVariant::Secondary,
                None,
                busy,
                p,
                dm,
                mono,
                cx.listener(|this, _, _, cx| {
                    run_reconnect_offline(this, cx);
                }),
            ));
        }

        if dev.link == Link::Network {
            let s = serial.clone();
            actions = actions.child(btn_icon(
                ("devices-disconn", idx),
                Some(Icon::Stop),
                "Disconnect",
                BtnVariant::Danger,
                None,
                busy,
                p,
                dm,
                mono,
                cx.listener(move |this, _, _, cx| {
                    run_disconnect(this, s.clone(), cx);
                }),
            ));
        }

        let click_serial = serial.clone();
        let row = list_row(
            ("devices-row", idx),
            is_selected,
            p,
            dm,
            cx.listener(move |this, _, _, cx| {
                let changed =
                    this.state.devices_ui.selected_serial.as_deref() != Some(click_serial.as_str());
                this.state.devices_ui.selected_serial = Some(click_serial.clone());
                if changed {
                    this.state.devices_ui.device_state = None;
                }
                cx.notify();
            }),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(2.0))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(
                            div()
                                .min_w_0()
                                .font_family(mono.clone())
                                .text_xs()
                                .font_weight(gpui::FontWeight::MEDIUM)
                                .text_color(p.ink)
                                .truncate()
                                .child(serial),
                        )
                        .child(tag_chip(link_label(dev.link), mono, p)),
                ),
        )
        .child(
            div()
                .w(px(160.0))
                .flex_none()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(2.0))
                .child(
                    div()
                        .text_xs()
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .text_color(p.ink)
                        .truncate()
                        .child(model_title),
                )
                .child(
                    div()
                        .font_family(mono.clone())
                        .text_xs()
                        .text_color(p.ink3)
                        .truncate()
                        .child(android_sub),
                ),
        )
        .child(
            div()
                .w(px(110.0))
                .flex_none()
                .flex()
                .items_center()
                .child(state_badge(reach_fit, reach_text, p)),
        )
        .child(
            div()
                .w(px(150.0))
                .flex_none()
                .flex()
                .items_center()
                .child(state_badge(peanuts_fit, peanuts_text, p)),
        )
        .child(actions);

        scroll = scroll.child(row);
    }

    scroll
}

fn render_test_state_section(ts: &TestState, p: &Palette, mono: &SharedString) -> Div {
    let mut col = div().flex().flex_col().gap_2();

    let game_label = match (&ts.game.name, &ts.game.title_id) {
        (Some(n), Some(id)) if ts.game.running => format!("{n} ({id})"),
        (None, Some(id)) if ts.game.running => id.clone(),
        _ if ts.game.running => "Running".to_string(),
        _ => ts
            .game
            .ended_as
            .as_deref()
            .map(|e| format!("Stopped ({e})"))
            .unwrap_or_else(|| "Idle".to_string()),
    };

    let build_label = ts
        .build
        .as_ref()
        .map(|b| match &b.version {
            Some(v) => format!("{} v{v} ({})", b.id, b.from),
            None => format!("{} ({})", b.id, b.from),
        })
        .unwrap_or_else(|| "Unknown".to_string());

    let push_label = if ts.push.there {
        if ts.push.enabled {
            "Present (enabled)"
        } else {
            "Present (disabled)"
        }
    } else {
        "Not pushed yet"
    };

    col = col
        .child(kv_row("Source", ts.file.label.clone(), mono, p))
        .child(kv_row("Title ID", ts.file.game_id.clone(), mono, p))
        .child(kv_row(
            "Fit",
            format!("{}/{} cheats fit", ts.fits, ts.total),
            mono,
            p,
        ))
        .child(kv_row(
            "App status",
            if ts.status_known {
                ts.app_version.as_deref().unwrap_or("Active").to_string()
            } else {
                "Waiting for command".to_string()
            },
            mono,
            p,
        ))
        .child(kv_row("Game", game_label, mono, p))
        .child(kv_row("Build", build_label, mono, p))
        .child(kv_row("Device copy", push_label, mono, p));

    if let Some(prob) = &ts.problem {
        col = col.child(
            div()
                .p_2p5()
                .rounded(px(5.0))
                .border_1()
                .border_color(p.warn_line)
                .bg(p.warn_bg)
                .text_xs()
                .text_color(p.warn)
                .child(prob.clone()),
        );
    }

    if !ts.push.builds.is_empty() {
        let mut builds_box = rule_box(p);
        for (b_idx, bc) in ts.push.builds.iter().enumerate() {
            let (fit, label) = copy_state_badge(bc.copy);
            builds_box = builds_box.child(
                div()
                    .id(("devices-build", b_idx))
                    .w_full()
                    .px_3()
                    .py_1p5()
                    .border_b_1()
                    .border_color(p.rule)
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .font_family(mono.clone())
                            .text_xs()
                            .text_color(p.ink)
                            .child(bc.build.clone()),
                    )
                    .child(state_badge(fit, label, p)),
            );
        }
        col = col.child(builds_box);
    }

    if !ts.cheats.is_empty() {
        let mut cheats_box = rule_box(p);
        for (c_idx, ch) in ts.cheats.iter().take(24).enumerate() {
            let (fit, _) = fit_state_badge(ch.fit);
            let status_tag = match ch.on {
                Some(true) => "on",
                Some(false) => "off",
                None => ch.run.as_str(),
            };
            cheats_box = cheats_box.child(
                div()
                    .id(("devices-cheat", c_idx))
                    .w_full()
                    .px_3()
                    .py_1p5()
                    .border_b_1()
                    .border_color(p.rule)
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(div().size(px(8.0)).flex_none().bg(fit.square_color(p)))
                            .child(
                                div()
                                    .min_w_0()
                                    .text_xs()
                                    .text_color(p.ink)
                                    .truncate()
                                    .child(ch.name.clone()),
                            ),
                    )
                    .child(tag_chip(status_tag.to_string(), mono, p)),
            );
        }
        col = col.child(cheats_box);
    }

    col
}

fn render_inspector(
    app: &MistelApp,
    sel_idx: usize,
    dev: &Device,
    p: &Palette,
    dm: &DensityMetrics,
    mono: &SharedString,
    cx: &mut Context<MistelApp>,
) -> AnyElement {
    let (reach_fit, reach_text) = reach_badge(dev);
    let busy = app.state.devices_ui.busy;
    let has_adb = active_adb(app).is_some();
    let active_input = app.state.active_input;
    let target_ready = device_target(dev).is_some();
    let lib_source = selected_library_source(app);
    let current_source = inspected_source();
    let has_source = current_source.is_some() || lib_source.is_some();
    let newer_conflict = app
        .state
        .devices_ui
        .last_error
        .as_deref()
        .is_some_and(|e| e.starts_with("newer:"));

    let skew_text = dev
        .clock_skew
        .map(|s| format!("{s} s"))
        .unwrap_or_else(|| "-".to_string());

    let mut pane = inspector_shell(app.state.inspector_width, p)
        .p_4()
        .gap_4()
        .child(
            div()
                .flex()
                .flex_col()
                .gap_1p5()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .child(
                            div()
                                .min_w_0()
                                .text_base()
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(p.ink)
                                .truncate()
                                .child(device_display_name(dev)),
                        )
                        .child(state_badge(reach_fit, reach_text.clone(), p)),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(
                            div()
                                .font_family(mono.clone())
                                .text_xs()
                                .text_color(p.ink3)
                                .truncate()
                                .child(dev.serial.clone()),
                        )
                        .child(tag_chip(link_label(dev.link), mono, p)),
                ),
        );

    if let Some(err) = &app.state.devices_ui.last_error {
        pane = pane.child(
            div()
                .p_3()
                .rounded(px(5.0))
                .border_1()
                .border_color(p.bad_line)
                .bg(p.bad_bg)
                .text_xs()
                .text_color(p.bad)
                .child(err.clone()),
        );
    }

    if let Some(prob) = &dev.problem {
        pane = pane.child(
            div()
                .p_2p5()
                .rounded(px(5.0))
                .border_1()
                .border_color(p.warn_line)
                .bg(p.warn_bg)
                .text_xs()
                .text_color(p.warn)
                .child(prob.clone()),
        );
    }

    pane = pane.child(
        div()
            .flex()
            .flex_col()
            .child(section_head_icon(Some(Icon::Devices), "Device", None, p))
            .child(kv_row("Serial", dev.serial.clone(), mono, p))
            .child(kv_row("Link", link_label(dev.link), mono, p))
            .child(kv_row("State", reach_text, mono, p))
            .child(kv_row(
                "Maker",
                dev.maker.as_deref().unwrap_or("-").to_string(),
                mono,
                p,
            ))
            .child(kv_row(
                "Model",
                dev.model.as_deref().unwrap_or("-").to_string(),
                mono,
                p,
            ))
            .child(kv_row(
                "Android",
                dev.android.as_deref().unwrap_or("-").to_string(),
                mono,
                p,
            ))
            .child(kv_row("Clock skew", skew_text, mono, p)),
    );

    let mut peanuts_col = div().flex().flex_col().gap_2().child(section_head_icon(
        Some(Icon::Shield),
        "Peanuts Native",
        None,
        p,
    ));

    if dev.peanuts.is_empty() {
        let note = if dev.reach == Reach::Ready {
            "No Peanuts Native build installed on this device."
        } else {
            "Authorize and connect this device to inspect installed builds."
        };
        peanuts_col = peanuts_col.child(div().text_xs().text_color(p.ink3).child(note));
    } else {
        let mut pkg_box = rule_box(p);
        for (p_idx, pkg) in dev.peanuts.iter().enumerate() {
            let ver = pkg.version.as_deref().unwrap_or("-");
            let (fit, label) = if pkg.usable {
                (Fit::Ok, "Usable")
            } else {
                (Fit::Warn, "Read-only")
            };
            pkg_box = pkg_box.child(
                div()
                    .id(("devices-pkg", p_idx))
                    .w_full()
                    .px_3()
                    .py_2()
                    .border_b_1()
                    .border_color(p.rule)
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(2.0))
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(gpui::FontWeight::MEDIUM)
                                    .text_color(p.ink)
                                    .truncate()
                                    .child(pkg.label.clone()),
                            )
                            .child(
                                div()
                                    .font_family(mono.clone())
                                    .text_xs()
                                    .text_color(p.ink3)
                                    .truncate()
                                    .child(format!("{} | v{ver}", pkg.package)),
                            ),
                    )
                    .child(state_badge(fit, label, p)),
            );
        }
        peanuts_col = peanuts_col.child(pkg_box);
    }
    pane = pane.child(peanuts_col);

    let mut cheat_col = div()
        .flex()
        .flex_col()
        .gap_2()
        .child(section_head_icon(
            Some(Icon::File),
            "Live Cheat & Push",
            None,
            p,
        ))
        .child(render_text_field(
            "devices-push-title",
            &app.state.devices_ui.push_title,
            active_input == Some(InputId::DevicesPushTitle),
            Some(mono),
            None,
            p,
            focus_input(cx, InputId::DevicesPushTitle),
        ));

    let mut btn_row = div().flex().flex_wrap().gap_2().child(btn_icon(
        "devices-inspect-file",
        Some(Icon::Folder),
        "Inspect Cheat...",
        BtnVariant::Secondary,
        None,
        busy || !has_adb || !target_ready,
        p,
        dm,
        mono,
        cx.listener(|this, _, _, cx| {
            this.spawn_pick_file(
                "Choose cheat file or pack",
                "Mistel cheats",
                &["mncf", "mncp"],
                cx,
                |app, path, cx| {
                    run_inspect(
                        app,
                        SourceRef {
                            path,
                            in_pack: None,
                        },
                        cx,
                    );
                },
            );
        }),
    ));

    if let Some((lib_name, lib_src)) = lib_source {
        btn_row = btn_row.child(btn_icon(
            "devices-inspect-lib",
            Some(Icon::Library),
            format!("Inspect {lib_name}"),
            BtnVariant::Secondary,
            None,
            busy || !has_adb || !target_ready,
            p,
            dm,
            mono,
            cx.listener(move |this, _, _, cx| {
                run_inspect(this, lib_src.clone(), cx);
            }),
        ));
    }

    btn_row = btn_row.child(btn_icon(
        "devices-push",
        Some(Icon::ArrowRight),
        "Push to Device",
        BtnVariant::Primary,
        None,
        busy || !has_adb || !target_ready || !has_source,
        p,
        dm,
        mono,
        cx.listener(|this, _, _, cx| {
            run_push(this, false, cx);
        }),
    ));

    if newer_conflict {
        btn_row = btn_row.child(btn_icon(
            "devices-push-replace",
            Some(Icon::ArrowRight),
            "Replace Newer",
            BtnVariant::Danger,
            None,
            busy || !has_adb || !target_ready || !has_source,
            p,
            dm,
            mono,
            cx.listener(|this, _, _, cx| {
                run_push(this, true, cx);
            }),
        ));
    }

    cheat_col = cheat_col.child(btn_row);

    if !target_ready {
        cheat_col = cheat_col.child(
            div()
                .text_xs()
                .text_color(p.ink3)
                .child("Live inspect and push require a ready device with a Peanuts Native test or developer build."),
        );
    } else if let Some(ts) = &app.state.devices_ui.device_state {
        cheat_col = cheat_col.child(render_test_state_section(ts, p, mono));
    } else if let Some(src) = current_source {
        cheat_col = cheat_col.child(
            div()
                .font_family(mono.clone())
                .text_xs()
                .text_color(p.ink3)
                .child(format!("Ready to push: {}", src.path.display())),
        );
    } else {
        cheat_col = cheat_col.child(div().text_xs().text_color(p.ink3).child(
            "Choose Inspect Cheat... or select a library entry to check build fit and push.",
        ));
    }

    pane = pane.child(cheat_col);

    motion::slide_in_x(
        pane,
        ("devices-insp-anim", sel_idx),
        16.0,
        app.state.settings.motion,
    )
}

pub fn render(
    app: &mut MistelApp,
    p: &Palette,
    dm: &DensityMetrics,
    cx: &mut Context<MistelApp>,
) -> Div {
    let mono = app.state.fonts.mono.clone();
    let busy = app.state.devices_ui.busy;
    let installing_adb = app.state.devices_ui.installing_adb;
    let has_adb = active_adb(app).is_some();
    let has_managed = adb_install::managed_adb_path(&app.state.paths.data_dir).is_file();

    let dev_count = app
        .state
        .devices_ui
        .discovery
        .as_ref()
        .map(|d| d.devices.len())
        .unwrap_or(0);
    let mdns_count = app
        .state
        .devices_ui
        .discovery
        .as_ref()
        .map(|d| d.found.len())
        .unwrap_or(0);

    let subtitle = if busy {
        "Running ADB command...".to_string()
    } else if app.state.devices_ui.discovery.is_some() {
        format!("{dev_count} device(s) | {mdns_count} wireless service(s)")
    } else {
        "ADB device discovery, wireless pairing, and safe cheat push.".to_string()
    };

    let managed_btn = if has_managed {
        btn_icon(
            "devices-remove-adb",
            Some(Icon::Trash),
            "Remove Managed ADB",
            BtnVariant::Danger,
            None,
            busy || installing_adb,
            p,
            dm,
            &mono,
            cx.listener(|this, _, _, cx| {
                run_uninstall_managed(this, cx);
            }),
        )
    } else {
        btn_icon(
            "devices-install-adb",
            Some(Icon::Update),
            if installing_adb {
                "Installing ADB..."
            } else {
                "Install Managed ADB"
            },
            BtnVariant::Secondary,
            None,
            installing_adb,
            p,
            dm,
            &mono,
            cx.listener(|this, _, _, cx| {
                this.trigger_adb_install(cx);
            }),
        )
    };

    let right_actions = div()
        .flex()
        .items_center()
        .gap_2()
        .child(managed_btn)
        .child(btn_icon(
            "devices-restart",
            Some(Icon::Refresh),
            "Restart ADB Server",
            BtnVariant::Secondary,
            None,
            busy || !has_adb,
            p,
            dm,
            &mono,
            cx.listener(|this, _, _, cx| {
                run_restart_server(this, cx);
            }),
        ))
        .child(btn_icon_spin(
            "devices-refresh",
            Icon::Refresh,
            busy,
            if busy {
                "Working..."
            } else {
                "Refresh Devices"
            },
            BtnVariant::Primary,
            busy || !has_adb,
            p,
            dm,
            app.state.settings.motion,
            cx.listener(|this, _, _, cx| {
                run_discover(this, cx);
            }),
        ))
        .into_any_element();

    let adb_bar = render_adb_status_bar(app, p, &mono);
    let wireless_bar = render_wireless_bar(app, p, dm, &mono, cx);
    let list_scroll = render_device_list(app, p, dm, &mono, cx);
    let inspector = selected_device(app)
        .map(|(sel_idx, dev)| render_inspector(app, sel_idx, &dev, p, dm, &mono, cx));

    let main_col = div()
        .flex_1()
        .min_w_0()
        .min_h_0()
        .h_full()
        .flex()
        .flex_col()
        .child(adb_bar)
        .child(wireless_bar)
        .child(table_head(
            &[
                ("Serial / Link", None, false),
                ("Model", Some(160.0), false),
                ("State", Some(110.0), false),
                ("Peanuts", Some(150.0), false),
                ("Actions", Some(230.0), true),
            ],
            p,
        ))
        .child(list_scroll);

    let insp_dragging = matches!(app.state.active_drag, Some(ResizeDrag::Inspector { .. }));
    div()
        .size_full()
        .min_h_0()
        .min_w_0()
        .flex()
        .flex_col()
        .child(page_head("Devices", subtitle, Some(right_actions), p))
        .child(
            div()
                .flex_1()
                .min_h_0()
                .min_w_0()
                .flex()
                .child(main_col)
                .when_some(inspector, |d, insp| {
                    d.child(resize_handle_v(
                        "dev-insp-resize",
                        insp_dragging,
                        p,
                        cx.listener(|this, ev: &gpui::MouseDownEvent, _, cx| {
                            this.state.active_drag = Some(ResizeDrag::Inspector {
                                start_x: f32::from(ev.position.x),
                                start_w: this.state.inspector_width,
                            });
                            cx.notify();
                        }),
                    ))
                    .child(insp)
                }),
        )
}
