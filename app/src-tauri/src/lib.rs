//! The Tauri shell of the Mistel app: the window and the commands the interface calls.
//! The work itself (port, release, keys, check, library index) lives in the `mistel-core` crate.

pub mod library;

use std::path::PathBuf;

use library::{Config, Copied, CopyItem, PackDetails, RunProgress, Runs};
use mistel_core::keystore::KeyInfo;
use mistel_core::library::Index;
use mistel_core::{Error, Result};
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, State};

/// What the status bar shows about the backend.
#[derive(Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AppInfo {
    /// Version of this app, shown as the core version until `mistel-core` lands.
    pub version: &'static str,
    /// The `.mncf` format version the app reads and writes.
    pub format: &'static str,
    /// `windows`, `linux` or another `std::env::consts::OS` value.
    pub os: &'static str,
}

/// Returns the version facts for the status bar.
#[tauri::command]
fn app_info() -> AppInfo {
    AppInfo {
        version: env!("CARGO_PKG_VERSION"),
        format: "mncf/1",
        os: std::env::consts::OS,
    }
}

fn config_dir(app: &AppHandle) -> Result<PathBuf> {
    app.path()
        .app_config_dir()
        .map_err(|e| Error::Io(e.to_string()))
}

fn progress<'a>(app: &'a AppHandle, run: &'static str) -> impl Fn(usize, usize) + Send + Sync + 'a {
    move |done, total| {
        let _ = app.emit(
            "run-progress",
            RunProgress {
                run: run.into(),
                done,
                total,
            },
        );
    }
}

/// Runs blocking work off the window's thread.
async fn blocking<T: Send + 'static>(f: impl FnOnce() -> Result<T> + Send + 'static) -> Result<T> {
    tauri::async_runtime::spawn_blocking(f)
        .await
        .map_err(|e| Error::Io(e.to_string()))?
}

#[tauri::command]
fn library_config(app: AppHandle) -> Result<Config> {
    library::load_config(&config_dir(&app)?)
}

#[tauri::command]
fn set_library_config(app: AppHandle, config: Config) -> Result<()> {
    library::save_config(&config_dir(&app)?, &config)
}

#[tauri::command]
fn own_keys(app: AppHandle) -> Result<Vec<KeyInfo>> {
    library::own_keys(&config_dir(&app)?)
}

/// Scans the library folders; `run-progress` events with run `scan` tell how far.
#[tauri::command]
async fn library_scan(app: AppHandle) -> Result<Index> {
    let config = library::load_config(&config_dir(&app)?)?;
    blocking(move || library::scan(&app.state::<Runs>(), &config, &progress(&app, "scan"))).await
}

#[tauri::command]
async fn pack_read(app: AppHandle, path: PathBuf) -> Result<PackDetails> {
    let dir = config_dir(&app)?;
    blocking(move || library::read_pack(&path, &dir)).await
}

#[tauri::command]
async fn copy_states(items: Vec<CopyItem>) -> Result<Vec<String>> {
    blocking(move || Ok(library::copy_states(&items))).await
}

/// Copies files; `run-progress` events with run `copy` tell how far.
#[tauri::command]
async fn copy_files(app: AppHandle, items: Vec<CopyItem>) -> Result<Copied> {
    blocking(move || library::copy_run(&app.state::<Runs>(), &items, &progress(&app, "copy"))).await
}

/// Stops a run (`scan` or `copy`) between two files. False when it was not running.
#[tauri::command]
fn cancel_run(runs: State<'_, Runs>, run: String) -> bool {
    runs.cancel(&run)
}

/// Starts the app.
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(Runs::default())
        .invoke_handler(tauri::generate_handler![
            app_info,
            library_config,
            set_library_config,
            own_keys,
            library_scan,
            pack_read,
            copy_states,
            copy_files,
            cancel_run
        ])
        .run(tauri::generate_context!())
        .expect("the Mistel window could not start");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn app_info_names_this_build() {
        let info = app_info();
        assert_eq!(info.version, env!("CARGO_PKG_VERSION"));
        assert_eq!(info.format, "mncf/1");
        assert_eq!(info.os, std::env::consts::OS);
    }
}
