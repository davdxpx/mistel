//! The Tauri shell of the Mistel app: the window and the commands the interface calls.
//! The work itself (port, release, keys, check, library index) lives in the `mistel-core` crate.

use std::path::PathBuf;
use std::sync::Arc;

use serde::Serialize;
use tauri::State;

pub mod editor;
pub mod launch;
pub mod update;

pub mod convert;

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
