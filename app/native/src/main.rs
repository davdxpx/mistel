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

use gpui::{
    prelude::*, px, size, App, Bounds, TitlebarOptions, WindowBounds, WindowDecorations,
    WindowOptions,
};
use gpui_platform::application;
use mistel_runtime::AppPaths;

use crate::app::MistelApp;
use crate::assets::load_local_fonts;

fn main() {
    application().run(|cx: &mut App| {
        let fonts = load_local_fonts(cx);
        let paths = AppPaths::resolve();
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
            |window, cx| {
                let entity = cx.new(|cx| MistelApp::new(paths, fonts, cx));
                let focus = entity.read(cx).focus_handle.clone();
                window.focus(&focus, cx);
                entity
            },
        )
        .detach_and_log_err(cx);

        cx.activate(true);
    });
}
