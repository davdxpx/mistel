//! The Tauri shell of the Mistel app: the window and the commands the interface calls.
//! The work itself (port, release, keys, check, library index) lives in the `mistel-core` crate.

pub mod convert;
pub mod editor;
pub mod launch;
pub mod library;
pub mod update;

use std::path::PathBuf;
use std::sync::Arc;

use library::{Config, Copied, CopyItem, PackDetails, RunProgress, Runs};
use mistel_core::keystore::KeyInfo;
use mistel_core::library::Index;
use mistel_core::{Error, Result as CoreResult};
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

fn config_dir(app: &AppHandle) -> CoreResult<PathBuf> {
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

/// Runs blocking core work off the window's thread.
async fn blocking_core<T: Send + 'static>(
    f: impl FnOnce() -> CoreResult<T> + Send + 'static,
) -> CoreResult<T> {
    tauri::async_runtime::spawn_blocking(f)
        .await
        .map_err(|e| Error::Io(e.to_string()))?
}

#[tauri::command]
fn library_config(app: AppHandle) -> CoreResult<Config> {
    library::load_config(&config_dir(&app)?)
}

#[tauri::command]
fn set_library_config(app: AppHandle, config: Config) -> CoreResult<()> {
    library::save_config(&config_dir(&app)?, &config)
}

#[tauri::command]
fn own_keys(app: AppHandle) -> CoreResult<Vec<KeyInfo>> {
    library::own_keys(&config_dir(&app)?)
}

/// Scans the library folders; `run-progress` events with run `scan` tell how far.
#[tauri::command]
async fn library_scan(app: AppHandle) -> CoreResult<Index> {
    let config = library::load_config(&config_dir(&app)?)?;
    blocking_core(move || library::scan(&app.state::<Runs>(), &config, &progress(&app, "scan")))
        .await
}

#[tauri::command]
async fn pack_read(app: AppHandle, path: PathBuf) -> CoreResult<PackDetails> {
    let dir = config_dir(&app)?;
    blocking_core(move || library::read_pack(&path, &dir)).await
}

#[tauri::command]
async fn copy_states(items: Vec<CopyItem>) -> CoreResult<Vec<String>> {
    blocking_core(move || Ok(library::copy_states(&items))).await
}

/// Copies files; `run-progress` events with run `copy` tell how far.
#[tauri::command]
async fn copy_files(app: AppHandle, items: Vec<CopyItem>) -> CoreResult<Copied> {
    blocking_core(move || library::copy_run(&app.state::<Runs>(), &items, &progress(&app, "copy")))
        .await
}

/// Stops a run (`scan` or `copy`) between two files. False when it was not running.
#[tauri::command]
fn cancel_run(runs: State<'_, Runs>, run: String) -> bool {
    runs.cancel(&run)
}

type Editor<'a> = State<'a, Arc<editor::EditorState>>;

/// Runs work that reads files away from the window's thread.
async fn blocking<T: Send + 'static>(
    f: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(f)
        .await
        .map_err(|e| e.to_string())?
}

/// A cheat file's text, for a new editor tab.
#[tauri::command]
async fn mncf_read(path: PathBuf) -> Result<editor::FileText, String> {
    blocking(move || editor::read_text(&path)).await
}

/// What the form shows of a text, or why it does not read.
#[tauri::command]
fn mncf_parse(text: String) -> editor::Parsed {
    editor::parse(&text)
}

/// One form change, written back through the format library.
#[tauri::command]
fn mncf_edit(text: String, edit: editor::Edit) -> Result<editor::Edited, String> {
    editor::edit(&text, edit)
}

/// The live check of the text in the editor.
#[tauri::command]
async fn mncf_check(
    state: Editor<'_>,
    request: editor::CheckRequest,
) -> Result<editor::Check, String> {
    let st = state.inner().clone();
    blocking(move || Ok(editor::check(&st, &request))).await
}

/// Saves the editor's text to its file.
#[tauri::command]
async fn mncf_save(path: PathBuf, text: String) -> Result<(), String> {
    blocking(move || editor::save(&path, &text)).await
}

/// The cheat files and packs the system handed to Mistel since the interface last asked.
#[tauri::command]
fn opened_files(opened: State<'_, launch::Opened>) -> Vec<PathBuf> {
    opened.take()
}

/// Looks for a newer release of the app.
#[tauri::command]
async fn update_check(app: tauri::AppHandle) -> Result<update::UpdateState, String> {
    update::check(&app).await
}

/// Installs the newer release and starts it.
#[tauri::command]
async fn update_install(app: tauri::AppHandle) -> Result<(), String> {
    update::install(app).await
}

/// Starts the app.
pub fn run() {
    let cwd = std::env::current_dir().unwrap_or_default();
    let started_with = launch::files_in(std::env::args_os().skip(1), &cwd);
    tauri::Builder::default()
        // First, so that a second start hands over its files before anything else runs.
        .plugin(tauri_plugin_single_instance::init(launch::second_start))
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .manage(Runs::default())
        .manage(Arc::new(editor::EditorState::default()))
        .manage(launch::Opened::new(started_with))
        .manage(Arc::new(convert::ConvertState::default()))
        .invoke_handler(tauri::generate_handler![
            app_info,
            mncf_read,
            mncf_parse,
            mncf_edit,
            mncf_check,
            mncf_save,
            library_config,
            set_library_config,
            own_keys,
            library_scan,
            pack_read,
            copy_states,
            copy_files,
            cancel_run,
            opened_files,
            update_check,
            update_install,
            convert::convert_inspect,
            convert::convert_dumps,
            convert::convert_run,
            convert::convert_stop,
            convert::convert_save,
            convert::convert_back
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
