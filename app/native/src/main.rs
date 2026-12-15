#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
//! Native GPUI desktop entry point for Mistel.

mod app;
mod assets;
mod components;
mod icons;
mod motion;
mod screens;
mod setup;
mod shell;
mod state;
mod streaming;
mod text_input;
mod theme;

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::mpsc;
use std::time::Duration;

use gpui::{
    prelude::*, px, size, App, Bounds, TitlebarOptions, WindowBounds, WindowDecorations,
    WindowOptions,
};
use gpui_platform::application;
use mistel_runtime::{instance, AppPaths};

use crate::app::MistelApp;
use crate::assets::{load_local_fonts, FontSet};
use crate::state::MistelState;

fn collect_startup_paths() -> Vec<PathBuf> {
    let cwd = std::env::current_dir().ok();
    std::env::args_os()
        .skip(1)
        .filter_map(|arg| {
            let s = arg.to_string_lossy();
            if s.is_empty() || s.starts_with("--") {
                return None;
            }
            let p = PathBuf::from(&arg);
            if p.is_relative() {
                if let Some(dir) = cwd.as_ref() {
                    return Some(dir.join(p));
                }
            }
            Some(p)
        })
        .collect()
}

struct PendingBootstrap {
    paths: AppPaths,
    fonts: FontSet,
    startup_paths: Vec<PathBuf>,
    instance_guard: Option<instance::InstanceGuard>,
    instance_rx: Option<mpsc::Receiver<Vec<PathBuf>>>,
}

fn open_startup_paths_headless(
    paths: AppPaths,
    fonts: FontSet,
    startup_paths: Vec<PathBuf>,
) -> MistelState {
    let mut state = MistelState::load(paths, fonts);
    for p in startup_paths {
        state.open_external_path(p);
    }
    state
}

fn main() {
    let paths = AppPaths::resolve();
    let startup_paths = collect_startup_paths();
    if instance::try_handoff_to_running(&paths.data_dir, &startup_paths) {
        return;
    }
    let (instance_guard, instance_rx) = match instance::start_instance_listener(&paths.data_dir) {
        Ok((g, rx)) => (Some(g), Some(rx)),
        Err(_) => (None, None),
    };

    application().run(move |cx: &mut App| {
        let fonts = load_local_fonts(cx);
        let bounds = Bounds::centered(None, size(px(1240.0), px(780.0)), cx);
        let pending = Rc::new(RefCell::new(Some(PendingBootstrap {
            paths,
            fonts,
            startup_paths,
            instance_guard,
            instance_rx,
        })));
        let pending_win = Rc::clone(&pending);

        let open_task = cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(TitlebarOptions {
                    title: Some("Mistel".into()),
                    appears_transparent: true,
                    traffic_light_position: None,
                }),
                window_decorations: Some(WindowDecorations::Client),
                window_min_size: Some(size(px(900.0), px(580.0))),
                app_id: Some("io.github.davdxpx.mistel".to_string()),
                ..Default::default()
            },
            move |window, cx| {
                let boot = pending_win
                    .borrow_mut()
                    .take()
                    .expect("bootstrap payload consumed once");
                let entity = cx.new(|cx| {
                    MistelApp::new(
                        boot.paths,
                        boot.fonts,
                        boot.startup_paths,
                        boot.instance_guard,
                        boot.instance_rx,
                        cx,
                    )
                });
                let focus = entity.read(cx).focus_handle.clone();
                window.focus(&focus, cx);
                entity
            },
        );

        cx.spawn(async move |cx| {
            let err = match open_task.await {
                Ok(_) => return,
                Err(err) => err,
            };
            eprintln!(
                "mistel-app: graphical window unavailable ({err:#}); continuing headless session"
            );
            let Some(boot) = pending.borrow_mut().take() else {
                return;
            };
            let _instance_guard = boot.instance_guard;
            let mut state = open_startup_paths_headless(boot.paths, boot.fonts, boot.startup_paths);
            if let Some(rx) = boot.instance_rx {
                loop {
                    while let Ok(batch) = rx.try_recv() {
                        for p in batch {
                            state.open_external_path(p);
                        }
                    }
                    cx.background_executor()
                        .timer(Duration::from_millis(100))
                        .await;
                }
            }
        })
        .detach();

        cx.activate(true);
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::SharedString;

    #[test]
    fn headless_fallback_records_opened_mncf_files_in_open_tabs() {
        let root =
            std::env::temp_dir().join(format!("mistel-headless-tabs-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let paths = AppPaths::from_root(&root);
        paths.ensure_dirs().unwrap();

        let cheat = concat!(
            "format = \"mncf/1\"\n",
            "name = \"Lumen Drift cheats\"\n\n",
            "[game]\n",
            "platform = \"switch\"\n",
            "id = \"0100000000ABC000\"\n\n",
            "[[cheat]]\n",
            "id = \"moon-jump\"\n",
            "name = \"Moon jump\"\n",
            "  [[cheat.write]]\n",
            "  at = { region = \"heap\", offset = 0x40 }\n",
            "  type = \"u8\"\n",
            "  value = 1\n",
        );
        let first = root.join("lumen-drift.mncf");
        let second = root.join("night-tide.mncf");
        std::fs::write(&first, cheat).unwrap();
        std::fs::write(&second, cheat).unwrap();

        let fonts = FontSet {
            sans: SharedString::from("Segoe UI"),
            mono: SharedString::from("Cascadia Mono"),
            bundled_sans_loaded: false,
            bundled_mono_loaded: false,
        };

        let mut state = open_startup_paths_headless(paths.clone(), fonts, vec![first]);
        assert!(state.open_external_path(second));

        let tabs_json = std::fs::read_to_string(paths.data_dir.join("open_tabs.json")).unwrap();
        assert!(tabs_json.contains("lumen-drift.mncf"));
        assert!(tabs_json.contains("night-tide.mncf"));

        let _ = std::fs::remove_dir_all(&root);
    }
}
