//! The Tauri shell of the Mistel app: the window and the commands the interface calls.
//! The work itself (port, release, keys, check, library index) lives in the `mistel-core` crate.

use std::path::PathBuf;
use std::sync::Arc;

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, State};

pub mod device;
pub mod editor;
pub mod launch;
pub mod update;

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

// ---- Test on a device (device.rs): adb is called from here, never from the interface ----

fn adb_program(adb: Option<PathBuf>) -> Result<device::adb::Program, String> {
    device::find_adb(adb.as_deref())
        .map(device::adb::Program)
        .map_err(|looked| format!("adb was not found. Looked in: {}", looked.join(", ")))
}

/// Every device adb knows, with its Peanuts builds; where adb is not found, where it was looked for.
#[tauri::command]
async fn device_discover(
    app: AppHandle,
    adb: Option<PathBuf>,
) -> Result<device::Discovery, String> {
    blocking(move || {
        Ok(match device::find_adb(adb.as_deref()) {
            Ok(p) => device::discover(
                &device::adb::Program(p.clone()),
                &p,
                &app.state::<device::Seen>(),
            ),
            Err(looked) => device::Discovery {
                adb: device::AdbInfo {
                    looked,
                    ..Default::default()
                },
                ..Default::default()
            },
        })
    })
    .await
}

#[tauri::command]
async fn device_connect(adb: Option<PathBuf>, address: String) -> Result<String, String> {
    blocking(move || device::connect(&adb_program(adb)?, &address)).await
}

#[tauri::command]
async fn device_pair(
    adb: Option<PathBuf>,
    address: String,
    code: String,
) -> Result<String, String> {
    blocking(move || device::pair(&adb_program(adb)?, &address, &code)).await
}

/// What the Test screen shows for a cheat file or pack on a device.
#[tauri::command]
async fn device_state(
    adb: Option<PathBuf>,
    request: device::StateRequest,
) -> Result<device::TestState, String> {
    blocking(move || {
        let loaded = device::load(&request.source)?;
        device::state(&adb_program(adb)?, &request, &loaded)
    })
    .await
}

/// Puts the source into the game's cheats folder in Peanuts; the number of builds written.
#[tauri::command]
async fn device_push(
    adb: Option<PathBuf>,
    request: device::StateRequest,
    replace_newer: bool,
) -> Result<usize, String> {
    blocking(move || {
        let loaded = device::load(&request.source)?;
        device::push(&adb_program(adb)?, &request, &loaded, replace_newer)
    })
    .await
}

/// Where Mistel keeps the env files it has to put back on a device ([`device::save::Journal`]).
fn journal(app: &AppHandle) -> Result<device::save::Journal, String> {
    app.path()
        .app_data_dir()
        .map(|d| device::save::Journal(d.join("device")))
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn device_hello(
    app: AppHandle,
    adb: Option<PathBuf>,
    target: device::Target,
) -> Result<device::Said, String> {
    let journal = journal(&app)?;
    blocking(move || device::hello(&adb_program(adb)?, &target, &journal)).await
}

/// Starts (`start`) or ends the game on the device.
#[tauri::command]
async fn device_game(
    app: AppHandle,
    adb: Option<PathBuf>,
    target: device::Target,
    title: String,
    start: bool,
) -> Result<device::Said, String> {
    let journal = journal(&app)?;
    blocking(move || {
        device::run_game(
            &adb_program(adb)?,
            &target,
            &title,
            start,
            &journal,
            &device::sleep,
        )
    })
    .await
}

#[tauri::command]
async fn device_cheat(
    adb: Option<PathBuf>,
    target: device::Target,
    title: String,
    key: String,
    on: bool,
) -> Result<device::Said, String> {
    blocking(move || device::set_cheat(&adb_program(adb)?, &target, &title, &key, on)).await
}

#[tauri::command]
async fn device_stats(
    adb: Option<PathBuf>,
    target: device::Target,
) -> Result<device::Said, String> {
    blocking(move || device::ask_stats(&adb_program(adb)?, &target)).await
}

/// Follows the device's log: `device-log` events, one a line about cheats.
#[tauri::command]
fn device_log_start(
    app: AppHandle,
    stream: State<'_, device::log::Stream>,
    adb: Option<PathBuf>,
    serial: String,
) -> Result<(), String> {
    let program = adb_program(adb)?;
    let ended = app.clone();
    stream.start(
        &program,
        &serial,
        300,
        move |line| {
            let _ = app.emit("device-log", line);
        },
        move || {
            let _ = ended.emit("device-log-ended", ());
        },
    )
}

#[tauri::command]
fn device_log_stop(stream: State<'_, device::log::Stream>) {
    stream.stop();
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
        .manage(device::log::Stream::default())
        .manage(device::Seen::default())
        .manage(launch::Opened::new(started_with))
        .invoke_handler(tauri::generate_handler![
            app_info,
            mncf_read,
            mncf_parse,
            mncf_edit,
            mncf_check,
            mncf_save,
            device_discover,
            device_connect,
            device_pair,
            device_state,
            device_push,
            device_hello,
            device_game,
            device_cheat,
            device_stats,
            device_log_start,
            device_log_stop,
            opened_files,
            update_check,
            update_install
        ])
        .build(tauri::generate_context!())
        .expect("the Mistel window could not start")
        .run(|app, event| {
            // a child outlives its parent on Windows: the device's log stops with the app
            if let tauri::RunEvent::Exit = event {
                app.state::<device::log::Stream>().stop();
            }
        });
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
