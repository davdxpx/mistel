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

use std::path::PathBuf;

use gpui::{
    prelude::*, px, size, App, Bounds, TitlebarOptions, WindowBounds, WindowDecorations,
    WindowOptions,
};
use gpui_platform::application;
use mistel_runtime::{instance, AppPaths};

use crate::app::MistelApp;
use crate::assets::load_local_fonts;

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

        cx.open_window(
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
                let entity = cx.new(|cx| {
                    MistelApp::new(paths, fonts, startup_paths, instance_guard, instance_rx, cx)
                });
                let focus = entity.read(cx).focus_handle.clone();
                window.focus(&focus, cx);
                entity
            },
        )
        .detach_and_log_err(cx);

        cx.activate(true);
    });
}
