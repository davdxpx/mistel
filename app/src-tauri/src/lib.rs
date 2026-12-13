//! The Tauri shell of the Mistel app: the window and the commands the interface calls.
//! The work itself (port, release, keys, check, library index) lives in the `mistel-core` crate.

pub mod convert;
pub mod device;
pub mod editor;
pub mod launch;
pub mod library;
pub mod port;
pub mod release;
pub mod settings;
pub mod studio;
pub mod toolchain;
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

// ---- Test on a device (device.rs): adb is called from here, never from the interface ----

pub(crate) fn managed_dir(app: &AppHandle) -> Option<PathBuf> {
    app.path()
        .app_data_dir()
        .ok()
        .map(|d| device::install::managed_dir(&d))
}

fn find_adb_with_path(app: &AppHandle, adb: Option<&PathBuf>) -> Result<(PathBuf, bool), String> {
    let mdir = managed_dir(app);
    device::find_adb(adb.map(PathBuf::as_path), mdir.as_deref())
        .map(|p| {
            let managed = device::is_managed(&p, mdir.as_deref());
            (p, managed)
        })
        .map_err(|looked| format!("adb was not found. Looked in: {}", looked.join(", ")))
}

fn adb_program(app: &AppHandle, adb: Option<PathBuf>) -> Result<device::adb::Program, String> {
    find_adb_with_path(app, adb.as_ref()).map(|(p, _)| device::adb::Program(p))
}

/// Every device adb knows, with its Peanuts builds; where adb is not found, where it was looked for.
#[tauri::command]
async fn device_discover(
    app: AppHandle,
    adb: Option<PathBuf>,
) -> Result<device::Discovery, String> {
    blocking(move || {
        let mdir = managed_dir(&app);
        Ok(match device::find_adb(adb.as_deref(), mdir.as_deref()) {
            Ok(p) => {
                let managed = device::is_managed(&p, mdir.as_deref());
                device::discover_with(
                    &device::adb::Program(p.clone()),
                    &p,
                    managed,
                    &app.state::<device::Seen>(),
                )
            }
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
async fn device_connect(
    app: AppHandle,
    adb: Option<PathBuf>,
    address: String,
) -> Result<String, String> {
    blocking(move || device::connect(&adb_program(&app, adb)?, &address)).await
}

#[tauri::command]
async fn device_pair(
    app: AppHandle,
    adb: Option<PathBuf>,
    address: String,
    code: String,
) -> Result<device::PairOutcome, String> {
    blocking(move || device::pair(&adb_program(&app, adb)?, &address, &code)).await
}

#[tauri::command]
async fn device_adb_install(
    app: AppHandle,
    control: State<'_, Arc<device::install::InstallControl>>,
) -> Result<device::install::InstallResult, String> {
    let (_guard, cancel) = control.begin()?;
    let data = app.path().app_data_dir().map_err(|e| e.to_string())?;
    app.state::<device::log::Stream>().stop();
    let emit_app = app.clone();
    device::install::install_platform_tools(&data, &cancel, move |progress| {
        let _ = emit_app.emit("adb-install-progress", progress);
    })
    .await
}

#[tauri::command]
fn device_adb_install_cancel(control: State<'_, Arc<device::install::InstallControl>>) -> bool {
    control.request_cancel()
}

#[tauri::command]
async fn device_adb_remove(app: AppHandle) -> Result<(), String> {
    let data = app.path().app_data_dir().map_err(|e| e.to_string())?;
    app.state::<device::log::Stream>().stop();
    blocking(move || device::install::uninstall_managed(&data)).await
}

#[tauri::command]
async fn device_adb_restart(
    app: AppHandle,
    adb: Option<PathBuf>,
) -> Result<device::Discovery, String> {
    blocking(move || {
        let (path, managed) = find_adb_with_path(&app, adb.as_ref())?;
        device::restart_server(
            &device::adb::Program(path.clone()),
            &path,
            managed,
            &app.state::<device::Seen>(),
        )
    })
    .await
}

#[tauri::command]
async fn device_adb_reconnect(
    app: AppHandle,
    adb: Option<PathBuf>,
) -> Result<device::Discovery, String> {
    blocking(move || {
        let (path, managed) = find_adb_with_path(&app, adb.as_ref())?;
        device::reconnect_offline(
            &device::adb::Program(path.clone()),
            &path,
            managed,
            &app.state::<device::Seen>(),
        )
    })
    .await
}

#[tauri::command]
async fn device_disconnect(
    app: AppHandle,
    adb: Option<PathBuf>,
    address: String,
) -> Result<device::Discovery, String> {
    blocking(move || {
        let (path, managed) = find_adb_with_path(&app, adb.as_ref())?;
        device::disconnect(
            &device::adb::Program(path.clone()),
            &path,
            managed,
            &app.state::<device::Seen>(),
            &address,
        )
    })
    .await
}

#[tauri::command]
async fn device_enable_wifi(
    app: AppHandle,
    adb: Option<PathBuf>,
    serial: String,
) -> Result<String, String> {
    blocking(move || device::enable_wifi(&adb_program(&app, adb)?, &serial)).await
}

/// What the Test screen shows for a cheat file or pack on a device.
#[tauri::command]
async fn device_state(
    app: AppHandle,
    adb: Option<PathBuf>,
    request: device::StateRequest,
) -> Result<device::TestState, String> {
    blocking(move || {
        let loaded = device::load(&request.source)?;
        device::state(&adb_program(&app, adb)?, &request, &loaded)
    })
    .await
}

/// Puts the source into the game's cheats folder in Peanuts; the number of builds written.
#[tauri::command]
async fn device_push(
    app: AppHandle,
    adb: Option<PathBuf>,
    request: device::StateRequest,
    replace_newer: bool,
) -> Result<usize, String> {
    blocking(move || {
        let loaded = device::load(&request.source)?;
        device::push(&adb_program(&app, adb)?, &request, &loaded, replace_newer)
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
    blocking(move || device::hello(&adb_program(&app, adb)?, &target, &journal)).await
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
            &adb_program(&app, adb)?,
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
    app: AppHandle,
    adb: Option<PathBuf>,
    target: device::Target,
    title: String,
    key: String,
    on: bool,
) -> Result<device::Said, String> {
    blocking(move || device::set_cheat(&adb_program(&app, adb)?, &target, &title, &key, on)).await
}

#[tauri::command]
async fn device_stats(
    app: AppHandle,
    adb: Option<PathBuf>,
    target: device::Target,
) -> Result<device::Said, String> {
    blocking(move || device::ask_stats(&adb_program(&app, adb)?, &target)).await
}

/// Follows the device's log: `device-log` events, one a line about cheats, and `device-log-ended` with `tag` when the
/// device's log ends on its own (not when the screen stops it).
#[tauri::command]
fn device_log_start(
    app: AppHandle,
    stream: State<'_, device::log::Stream>,
    adb: Option<PathBuf>,
    serial: String,
    tag: u64,
) -> Result<(), String> {
    let program = adb_program(&app, adb)?;
    let ended = app.clone();
    stream.start(
        &program,
        &serial,
        300,
        move |line| {
            let _ = app.emit("device-log", line);
        },
        // the screen's own mark for this stream: an end of another one is not this one's
        move || {
            let _ = ended.emit("device-log-ended", tag);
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

// ---- Settings (settings.rs): folders, keys in the keychain, the authors the player trusts ----

#[tauri::command]
fn settings_read(app: AppHandle) -> CoreResult<settings::Settings> {
    settings::load(&config_dir(&app)?)
}

/// Changes the settings the Settings screen sets, in one read and write; returns them as written.
#[tauri::command]
fn settings_patch(app: AppHandle, patch: settings::Patch) -> CoreResult<settings::Settings> {
    settings::patch(&config_dir(&app)?, &patch)
}

/// Where Mistel keeps its settings and its own data, for the About section.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppFolders {
    pub config: PathBuf,
    pub data: PathBuf,
}

#[tauri::command]
fn app_folders(app: AppHandle) -> CoreResult<AppFolders> {
    Ok(AppFolders {
        config: config_dir(&app)?,
        data: data_dir(&app)?,
    })
}

pub(crate) fn data_dir(app: &AppHandle) -> CoreResult<PathBuf> {
    app.path()
        .app_data_dir()
        .map_err(|e| Error::Io(e.to_string()))
}

#[tauri::command]
async fn keychain_state() -> CoreResult<settings::KeychainState> {
    blocking_core(|| {
        Ok(settings::keychain_state(
            &mistel_core::keystore::Keychain::new(),
        ))
    })
    .await
}

/// The player's keys with whether this computer holds each secret.
#[tauri::command]
async fn keys_list(app: AppHandle) -> CoreResult<Vec<settings::KeyRow>> {
    let dir = config_dir(&app)?;
    blocking_core(move || {
        let ok = settings::keychain_state(&mistel_core::keystore::Keychain::new()).ok;
        settings::key_rows(&settings::app_keys(&dir), ok)
    })
    .await
}

#[tauri::command]
async fn key_create(app: AppHandle, name: String) -> CoreResult<KeyInfo> {
    let dir = config_dir(&app)?;
    blocking_core(move || settings::app_keys(&dir).create(&name)).await
}

/// Takes a secret key file of `mistel keygen` into the keychain; the file stays where it is.
#[tauri::command]
async fn key_import(app: AppHandle, path: PathBuf) -> CoreResult<mistel_core::keystore::Brought> {
    let dir = config_dir(&app)?;
    blocking_core(move || settings::import(&settings::app_keys(&dir), &path)).await
}

/// The text of a key's public key file.
#[tauri::command]
fn key_public(app: AppHandle, key_id: String) -> CoreResult<String> {
    settings::app_keys(&config_dir(&app)?).export_public(&key_id)
}

#[tauri::command]
fn key_save_public(app: AppHandle, key_id: String, path: PathBuf) -> CoreResult<()> {
    settings::save_public(&settings::app_keys(&config_dir(&app)?), &key_id, &path)
}

/// Hands a key over to a new one; returns the new key.
#[tauri::command]
async fn key_rotate(app: AppHandle, key_id: String, name: String) -> CoreResult<KeyInfo> {
    let dir = config_dir(&app)?;
    blocking_core(move || settings::app_keys(&dir).rotate(&key_id, &name)).await
}

#[tauri::command]
fn key_finish_handover(app: AppHandle, key_id: String) -> CoreResult<KeyInfo> {
    settings::app_keys(&config_dir(&app)?).finish_handover(&key_id)
}

#[tauri::command]
fn key_revoke(app: AppHandle, key_id: String) -> CoreResult<KeyInfo> {
    settings::app_keys(&config_dir(&app)?).revoke(&key_id)
}

/// Writes an encrypted backup of a key to the file the player picked.
#[tauri::command]
async fn key_backup(
    app: AppHandle,
    key_id: String,
    passphrase: String,
    path: PathBuf,
) -> CoreResult<()> {
    let dir = config_dir(&app)?;
    // the passphrase moves into a value that is wiped when dropped, never copied
    let passphrase = zeroize::Zeroizing::new(passphrase);
    blocking_core(move || settings::backup(&settings::app_keys(&dir), &key_id, passphrase, &path))
        .await
}

#[tauri::command]
async fn key_restore(
    app: AppHandle,
    path: PathBuf,
    passphrase: String,
) -> CoreResult<mistel_core::keystore::Brought> {
    let dir = config_dir(&app)?;
    let passphrase = zeroize::Zeroizing::new(passphrase);
    blocking_core(move || settings::restore(&settings::app_keys(&dir), &path, passphrase)).await
}

#[tauri::command]
fn trust_read(app: AppHandle) -> CoreResult<mistel_core::trust::Trusted> {
    mistel_core::trust::TrustFile::new(&config_dir(&app)?).read()
}

/// What a text or a file gives, before it is added: the keys with their ids.
#[tauri::command]
fn trust_preview(
    app: AppHandle,
    text: Option<String>,
    path: Option<PathBuf>,
    name: Option<String>,
) -> CoreResult<mistel_core::trust::Trusted> {
    let text = trust_text(text, path)?;
    settings::read_keys(
        &settings::app_keys(&config_dir(&app)?),
        &text,
        name.as_deref(),
    )
}

fn trust_text(
    text: Option<String>,
    path: Option<PathBuf>,
) -> CoreResult<zeroize::Zeroizing<String>> {
    match (text, path) {
        (Some(t), _) => Ok(zeroize::Zeroizing::new(t)),
        (None, Some(p)) => mistel_core::trust::read_key_file(&p),
        (None, None) => Err(Error::Value("give a key as text or a file".into())),
    }
}

#[tauri::command]
fn trust_add(
    app: AppHandle,
    text: Option<String>,
    path: Option<PathBuf>,
    name: Option<String>,
) -> CoreResult<Vec<mistel_core::trust::TrustedKey>> {
    let dir = config_dir(&app)?;
    let text = trust_text(text, path)?;
    settings::trust_add(
        &settings::app_keys(&dir),
        &mistel_core::trust::TrustFile::new(&dir),
        &text,
        name.as_deref(),
    )
}

#[tauri::command]
fn trust_remove(app: AppHandle, key_id: String) -> CoreResult<()> {
    mistel_core::trust::TrustFile::new(&config_dir(&app)?).remove(&key_id)
}

/// The signature of a file or pack against the player's keys and the authors they trust: what the Test screen asks
/// before cheats from an unknown key go to a device.
#[tauri::command]
async fn signature_of(app: AppHandle, path: PathBuf) -> CoreResult<String> {
    let dir = config_dir(&app)?;
    blocking_core(move || {
        let trust = release_trust(&dir).ok();
        release::signature(&path, trust.as_ref())
    })
    .await
}

/// Which packs can take the new version of a file: signed by the player or unsigned, every file whole.
#[tauri::command]
async fn release_packs(app: AppHandle, paths: Vec<PathBuf>) -> CoreResult<Vec<release::PackUse>> {
    let dir = config_dir(&app)?;
    blocking_core(move || {
        let trust = release_trust(&dir).ok();
        let own: Vec<String> = settings::app_keys(&dir)
            .list()?
            .into_iter()
            .map(|k| k.key_id)
            .collect();
        Ok(release::packs_usable(&paths, trust.as_ref(), &own))
    })
    .await
}

// ---- Release (release.rs) ----

fn release_trust(dir: &std::path::Path) -> CoreResult<mncf::TrustList> {
    mistel_core::trust::everyone(
        &settings::app_keys(dir),
        &mistel_core::trust::TrustFile::new(dir),
    )
}

fn history_dir(app: &AppHandle) -> CoreResult<PathBuf> {
    Ok(data_dir(app)?.join("released"))
}

#[tauri::command]
async fn release_open(app: AppHandle, path: PathBuf) -> CoreResult<release::Opened> {
    let dir = config_dir(&app)?;
    let history = history_dir(&app)?;
    blocking_core(move || {
        let trust = release_trust(&dir).ok();
        release::open(&path, trust.as_ref(), &history)
    })
    .await
}

/// Runs `f` with what a release looks at: the player's keys, trust and dump folders.
fn with_context<T>(
    dir: &std::path::Path,
    state: &release::ReleaseState,
    f: impl FnOnce(&release::Context, &mistel_core::keystore::Keys) -> CoreResult<T>,
) -> CoreResult<T> {
    let keys = settings::app_keys(dir);
    let list = keys.list()?;
    let trust = release_trust(dir).ok();
    let folders = settings::load(dir)?.dump_folders;
    let cx = release::Context {
        keys: &list,
        trust: trust.as_ref(),
        dump_folders: &folders,
        state,
    };
    f(&cx, &keys)
}

#[tauri::command]
async fn release_preview(app: AppHandle, draft: release::Draft) -> CoreResult<release::Preview> {
    let dir = config_dir(&app)?;
    blocking_core(move || {
        let state = app.state::<release::Shared>();
        with_context(&dir, &state, |cx, _| release::preview(&draft, cx))
    })
    .await
}

/// Signs and writes the release; with `folder`, a copy there too. A file in the folder is replaced only with `replace`.
#[tauri::command]
async fn release_write(
    app: AppHandle,
    draft: release::Draft,
    folder: Option<PathBuf>,
    replace: bool,
) -> CoreResult<release::Outcome> {
    let dir = config_dir(&app)?;
    let history = history_dir(&app)?;
    blocking_core(move || {
        let state = app.state::<release::Shared>();
        with_context(&dir, &state, |cx, keys| {
            release::write(&draft, cx, keys, &history, folder.as_deref(), replace)
        })
    })
    .await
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
        .manage(device::log::Stream::default())
        .manage(device::Seen::default())
        .manage(Arc::new(device::install::InstallControl::default()))
        .manage(Arc::new(toolchain::ToolchainInstallControl::default()))
        .manage(launch::Opened::new(started_with))
        .manage(Arc::new(convert::ConvertState::default()))
        .manage(release::Shared::default())
        .manage(Arc::new(port::PortState::default()))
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
            device_adb_install,
            device_adb_install_cancel,
            device_adb_remove,
            device_adb_restart,
            device_adb_reconnect,
            device_disconnect,
            device_enable_wifi,
            device_state,
            device_push,
            device_hello,
            device_game,
            device_cheat,
            device_stats,
            device_log_start,
            device_log_stop,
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
            convert::convert_back,
            settings_read,
            settings_patch,
            app_folders,
            keychain_state,
            keys_list,
            key_create,
            key_import,
            key_public,
            key_save_public,
            key_rotate,
            key_finish_handover,
            key_revoke,
            key_backup,
            key_restore,
            trust_read,
            trust_preview,
            trust_add,
            trust_remove,
            signature_of,
            release_open,
            release_preview,
            release_write,
            release_packs,
            port::port_file,
            port::port_main,
            port::port_run,
            port::port_stop,
            port::port_forget,
            port::port_target,
            port::port_write,
            studio::studio_targets,
            studio::studio_verify,
            studio::studio_inspect_cert,
            studio::studio_compile_profile,
            studio::studio_export,
            studio::studio_export_signed,
            studio::studio_project_open,
            studio::studio_diff,
            studio::studio_content_list,
            studio::studio_content_preview,
            studio::studio_content_apply,
            studio::studio_content_save_recipe,
            studio::studio_display_plan,
            studio::studio_dump_inspect,
            studio::studio_init_project,
            studio::studio_adb_status,
            studio::studio_lab_discover,
            studio::studio_lab_validate_target,
            studio::studio_lab_push,
            studio::studio_lab_pull_seeds,
            studio::studio_lab_smoke,
            studio::studio_dump_link_set,
            studio::studio_dump_link_clear,
            studio::studio_read_image,
            studio::studio_compat_add_report,
            studio::studio_runtime_load,
            studio::studio_runtime_save,
            studio::studio_patches_check,
            studio::studio_patches_save,
            studio::studio_recomp_env_get,
            studio::studio_recomp_env_set,
            studio::studio_recomp_engines,
            studio::studio_recomp_connect_engine,
            studio::studio_toolchain_status,
            studio::studio_toolchain_install,
            studio::studio_toolchain_cancel,
            studio::studio_recomp_doctor,
            studio::studio_recomp_build_importer,
            studio::studio_recomp_probe,
            studio::studio_recomp_ingest,
            studio::studio_recomp_survey,
            studio::studio_recomp_pack,
            studio::studio_recomp_port_update,
            studio::studio_recomp_diagnose,
            studio::studio_recomp_next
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
