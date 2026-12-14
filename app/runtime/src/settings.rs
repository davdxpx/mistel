//! Persistent application settings (`settings.json`) plus signing key (`keys.toml`) and
//! trust list (`trusted.toml`) helpers.
//!
//! Backward-compatible with Mistel 0.1.x / 0.2.x `settings.json` and older `library.json`:
//! new v2 preferences default cleanly when loading an existing config file.

use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use mistel_core::error::{io_error, write_atomic};
use mistel_core::keystore::{Brought, KeyInfo, Keychain, Keys, SecretStore};
pub use mistel_core::trust::TrustedKey;
use mistel_core::trust::{self, TrustFile, Trusted};
use mistel_core::{Error, Result};
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

/// Folders and output targets configured for the cheat and pack library.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Config {
    pub folders: Vec<PathBuf>,
    pub dump_folders: Vec<PathBuf>,
    pub targets: Vec<Target>,
}

/// Destination folder or device target where cheats or packs are deployed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Target {
    pub name: String,
    pub path: PathBuf,
}

/// Active Mistel experience mode.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AppMode {
    Player,
    #[default]
    Studio,
}

/// Color theme selection.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ThemeMode {
    #[default]
    Light,
    Dark,
    System,
}

/// Dark mode sidebar leaf tint options for side-by-side comparison.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DarkLeafStyle {
    #[default]
    MutedLeaf,
    DeepOlive,
}

/// Row and control spacing density.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Density {
    #[default]
    Comfortable,
    Compact,
}

/// UI animation preference.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MotionMode {
    #[default]
    Full,
    Reduced,
    Off,
}

/// App self-update release channel.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum UpdateChannel {
    #[default]
    Stable,
    Beta,
}

/// App self-update check cadence.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum UpdateSchedule {
    #[default]
    OnStart,
    Daily,
    Manual,
}

/// Everything persisted in `settings.json` inside Mistel's config directory.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    pub folders: Vec<PathBuf>,
    pub dump_folders: Vec<PathBuf>,
    pub targets: Vec<Target>,
    pub output_folder: Option<PathBuf>,
    pub author: String,
    pub ask_unknown_keys: bool,
    pub trust_all_authors: bool,
    pub setup_completed: bool,
    pub app_mode: AppMode,
    pub theme: ThemeMode,
    pub dark_leaf_style: DarkLeafStyle,
    pub density: Density,
    pub motion: MotionMode,
    pub high_contrast: bool,
    pub workspace_root: Option<PathBuf>,
    pub active_engine_id: Option<String>,
    pub update_channel: UpdateChannel,
    pub update_schedule: UpdateSchedule,
    pub adb_path: Option<PathBuf>,
    pub recent_projects: Vec<PathBuf>,
}

impl Default for Settings {
    fn default() -> Settings {
        Settings {
            folders: vec![],
            dump_folders: vec![],
            targets: vec![],
            output_folder: None,
            author: String::new(),
            ask_unknown_keys: true,
            trust_all_authors: false,
            setup_completed: false,
            app_mode: AppMode::Studio,
            theme: ThemeMode::Light,
            dark_leaf_style: DarkLeafStyle::MutedLeaf,
            density: Density::Comfortable,
            motion: MotionMode::Full,
            high_contrast: false,
            workspace_root: None,
            active_engine_id: None,
            update_channel: UpdateChannel::Stable,
            update_schedule: UpdateSchedule::OnStart,
            adb_path: None,
            recent_projects: Vec::new(),
        }
    }
}

fn settings_file(dir: &Path) -> PathBuf {
    dir.join("settings.json")
}

/// Serializes read-modify-write operations on `settings.json`.
static LOCK: Mutex<()> = Mutex::new(());

/// Loads `settings.json`, migrating an older `library.json` once if present.
///
/// Unreadable or invalid JSON fails loudly rather than silently overwriting user data.
pub fn load(dir: &Path) -> Result<Settings> {
    let _one = LOCK.lock().unwrap_or_else(PoisonError::into_inner);
    load_unlocked(dir)
}

fn load_unlocked(dir: &Path) -> Result<Settings> {
    let file = settings_file(dir);
    match std::fs::read(&file) {
        Ok(data) => {
            return serde_json::from_slice(&data)
                .map_err(|e| Error::Value(format!("{}: {}", file.display(), e)))
        }
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(io_error(&file, &e)),
        Err(_) => {}
    }
    let old = dir.join("library.json");
    let config: Config = match std::fs::read(&old) {
        Ok(data) => serde_json::from_slice(&data)
            .map_err(|e| Error::Value(format!("{}: {}", old.display(), e)))?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Settings::default()),
        Err(e) => return Err(io_error(&old, &e)),
    };
    let s = Settings {
        folders: config.folders,
        dump_folders: config.dump_folders,
        targets: config.targets,
        ..Settings::default()
    };
    save(dir, &s)?;
    Ok(s)
}

/// Atomically writes `settings.json` in `dir`.
pub fn save(dir: &Path, s: &Settings) -> Result<()> {
    std::fs::create_dir_all(dir).map_err(|e| io_error(dir, &e))?;
    let data = serde_json::to_vec_pretty(s).map_err(|e| Error::Value(e.to_string()))?;
    write_atomic(&settings_file(dir), &data)
}

/// Extracts the library-folder subset from `settings.json`.
pub fn library_config(dir: &Path) -> Result<Config> {
    let s = load(dir)?;
    Ok(Config {
        folders: s.folders,
        dump_folders: s.dump_folders,
        targets: s.targets,
    })
}

/// Updates only the library-folder subset inside `settings.json`.
pub fn set_library_config(dir: &Path, c: &Config) -> Result<()> {
    change(dir, |s| {
        s.folders = c.folders.clone();
        s.dump_folders = c.dump_folders.clone();
        s.targets = c.targets.clone();
    })
    .map(|_| ())
}

/// Atomically reads, mutates, saves, and returns `settings.json`.
pub fn change(dir: &Path, f: impl FnOnce(&mut Settings)) -> Result<Settings> {
    let _one = LOCK.lock().unwrap_or_else(PoisonError::into_inner);
    let mut s = load_unlocked(dir)?;
    f(&mut s);
    save(dir, &s)?;
    Ok(s)
}

/// Partial update payload for settings fields.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Patch {
    #[serde(default, with = "maybe")]
    pub output_folder: Option<Option<PathBuf>>,
    pub author: Option<String>,
    pub ask_unknown_keys: Option<bool>,
    pub setup_completed: Option<bool>,
    pub app_mode: Option<AppMode>,
    pub theme: Option<ThemeMode>,
    pub dark_leaf_style: Option<DarkLeafStyle>,
    pub density: Option<Density>,
    pub motion: Option<MotionMode>,
    pub high_contrast: Option<bool>,
    #[serde(default, with = "maybe")]
    pub workspace_root: Option<Option<PathBuf>>,
    #[serde(default, with = "maybe")]
    pub active_engine_id: Option<Option<String>>,
    pub update_channel: Option<UpdateChannel>,
    pub update_schedule: Option<UpdateSchedule>,
}

/// Distinguishes omitted fields (`None`) from explicit `null` (`Some(None)`).
mod maybe {
    use serde::{Deserialize, Deserializer};
    pub fn deserialize<'de, D: Deserializer<'de>, T: Deserialize<'de>>(
        d: D,
    ) -> Result<Option<Option<T>>, D::Error> {
        Option::<T>::deserialize(d).map(Some)
    }
}

/// Applies a partial [`Patch`] to `settings.json`.
pub fn patch(dir: &Path, p: &Patch) -> Result<Settings> {
    change(dir, |s| {
        if let Some(o) = &p.output_folder {
            s.output_folder = o.clone();
        }
        if let Some(a) = &p.author {
            s.author = a.trim().to_string();
        }
        if let Some(k) = p.ask_unknown_keys {
            s.ask_unknown_keys = k;
        }
        if let Some(v) = p.setup_completed {
            s.setup_completed = v;
        }
        if let Some(v) = p.app_mode {
            s.app_mode = v;
        }
        if let Some(v) = p.theme {
            s.theme = v;
        }
        if let Some(v) = p.dark_leaf_style {
            s.dark_leaf_style = v;
        }
        if let Some(v) = p.density {
            s.density = v;
        }
        if let Some(v) = p.motion {
            s.motion = v;
        }
        if let Some(v) = p.high_contrast {
            s.high_contrast = v;
        }
        if let Some(v) = &p.workspace_root {
            s.workspace_root = v.clone();
        }
        if let Some(v) = &p.active_engine_id {
            s.active_engine_id = v.clone();
        }
        if let Some(v) = p.update_channel {
            s.update_channel = v;
        }
        if let Some(v) = p.update_schedule {
            s.update_schedule = v;
        }
    })
}

// ---- keys & trust ----

/// Whether the OS keychain answers, and what the user can do if not.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct KeychainState {
    pub ok: bool,
    pub message: Option<String>,
}

/// Probes the OS secret store without reading any real signing key.
pub fn keychain_state(store: &dyn SecretStore) -> KeychainState {
    match store.get("mistel-keychain-probe") {
        Ok(_) => KeychainState {
            ok: true,
            message: None,
        },
        Err(e) => KeychainState {
            ok: false,
            message: Some(if cfg!(target_os = "linux") {
                format!(
                    "No keychain answers ({e}). Mistel keeps secret keys in the Secret Service: start GNOME Keyring \
                     or KWallet (or install gnome-keyring), then open Settings again. Until then keys are listed but \
                     nothing can be signed."
                )
            } else {
                format!("The keychain does not answer ({e}). Until it does, keys are listed but nothing can be signed.")
            }),
        },
    }
}

/// Signing key entry surfaced to the UI.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct KeyRow {
    #[serde(flatten)]
    pub info: KeyInfo,
    pub keychain: bool,
}

/// Opens the OS-keychain-backed `Keys` store in `dir`.
pub fn app_keys(dir: &Path) -> Keys {
    Keys::new(dir, Box::new(Keychain::new()))
}

/// Lists signing keys without reading private key secrets from the keychain.
pub fn key_rows(keys: &Keys, keychain_ok: bool) -> Result<Vec<KeyRow>> {
    Ok(keys
        .list()?
        .into_iter()
        .map(|info| KeyRow {
            info,
            keychain: keychain_ok,
        })
        .collect())
}

/// Imports a secret key file from `mistel keygen` into the OS keychain.
pub fn import(keys: &Keys, path: &Path) -> Result<Brought> {
    let text = trust::read_key_file(path)?;
    let secret = text.lines().any(|l| l.trim_start().starts_with("secret"));
    if !secret && trust::parse_keys(&text, Some("x")).is_ok() {
        return Err(Error::Key(
            "this is a public key: signing needs the secret key file (.key) of mistel keygen. To trust its author, \
             add it under Authors you trust"
                .into(),
        ));
    }
    drop(text);
    keys.import_file(path)
}

const MAX_BACKUP: u64 = 64 * 1024;

/// Writes a passphrase-encrypted key backup to `path`.
pub fn backup(keys: &Keys, kid: &str, passphrase: Zeroizing<String>, path: &Path) -> Result<()> {
    let text = keys.backup(kid, &passphrase)?;
    write_atomic(path, text.as_bytes())
}

/// Restores a passphrase-encrypted key backup from `path`.
pub fn restore(keys: &Keys, path: &Path, passphrase: Zeroizing<String>) -> Result<Brought> {
    let meta = std::fs::metadata(path).map_err(|e| io_error(path, &e))?;
    if meta.len() > MAX_BACKUP {
        return Err(Error::Key(format!(
            "{} is too large for a key backup",
            path.display()
        )));
    }
    let data = std::fs::read(path).map_err(|e| io_error(path, &e))?;
    let text = String::from_utf8(data)
        .map_err(|_| Error::Key("not a key backup: the file is no text".into()))?;
    keys.restore(&text, &passphrase)
}

/// Exports the public key half of `kid` to `path`.
pub fn save_public(keys: &Keys, kid: &str, path: &Path) -> Result<()> {
    write_atomic(path, keys.export_public(kid)?.as_bytes())
}

/// Reads trusted author keys stored in `dir`.
pub fn trust_keys(dir: &Path) -> Result<Vec<TrustedKey>> {
    TrustFile::new(dir).read().map(|t| t.keys)
}

/// Parses trusted author keys while guarding against importing or revoking the user's own keys.
pub fn read_keys(keys: &Keys, text: &str, name: Option<&str>) -> Result<Trusted> {
    let t = trust::parse_keys(text, name)?;
    let own = keys.list()?;
    if let Some(k) = t
        .keys
        .iter()
        .find_map(|k| own.iter().find(|o| o.key_id == k.key_id))
    {
        return Err(Error::Key(format!(
            "{} is your own key; your own keys count as trusted already",
            k.name
        )));
    }
    let mine: Vec<&str> = own
        .iter()
        .filter(|o| o.state != "revoked" && t.revoked.contains(&o.key_id))
        .map(|o| o.name.as_str())
        .collect();
    if !mine.is_empty() {
        return Err(Error::Key(format!(
            "this list says your own key {} is no longer trusted. Mistel takes that from no list: if the key was \
             exposed, revoke it yourself under Signing keys",
            mine.join(" and ")
        )));
    }
    Ok(t)
}

/// Adds trusted author keys and revocations from `text` into `file`.
pub fn trust_add(
    keys: &Keys,
    file: &TrustFile,
    text: &str,
    name: Option<&str>,
) -> Result<Vec<TrustedKey>> {
    let t = read_keys(keys, text, name)?;
    let added = file.add(&t.keys)?;
    if !t.revoked.is_empty() {
        file.add_revoked(&t.revoked)?;
    }
    Ok(added)
}

#[cfg(test)]
mod tests {
    use super::*;
    use mistel_core::keystore::MemoryStore;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!(
            "mistel-runtime-settings-{}-{}",
            name,
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn v020_settings_json_loads_with_v2_defaults() {
        let d = tmp("compat");
        let old = r#"{"folders":["X:\\Cheats"],"dumpFolders":["Dumps"],"targets":[],"outputFolder":null,"author":"David","askUnknownKeys":false}"#;
        std::fs::write(d.join("settings.json"), old).unwrap();
        let s = load(&d).unwrap();
        assert_eq!(s.author, "David");
        assert!(!s.ask_unknown_keys);
        assert!(!s.setup_completed);
        assert_eq!(s.app_mode, AppMode::Studio);
        assert_eq!(s.theme, ThemeMode::Light);
        assert_eq!(s.dark_leaf_style, DarkLeafStyle::MutedLeaf);
        assert_eq!(s.density, Density::Comfortable);
        assert_eq!(s.motion, MotionMode::Full);
        assert_eq!(s.update_channel, UpdateChannel::Stable);
        assert_eq!(s.update_schedule, UpdateSchedule::OnStart);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn an_older_library_json_moves_in_and_stays() {
        let d = tmp("migrate");
        let old = r#"{"folders":["X:\\Cheats","cheats (2) #x"],"dumpFolders":["Dumps/unicode"],
            "targets":[{"name":"SD card","path":"Y:\\atmosphere"}]}"#;
        std::fs::write(d.join("library.json"), old).unwrap();
        let s = load(&d).unwrap();
        assert_eq!(
            s.folders,
            [PathBuf::from("X:\\Cheats"), PathBuf::from("cheats (2) #x")]
        );
        assert_eq!(s.dump_folders, [PathBuf::from("Dumps/unicode")]);
        assert_eq!(s.targets[0].name, "SD card");
        assert!(s.ask_unknown_keys);
        assert!(d.join("settings.json").exists());
        assert_eq!(
            std::fs::read_to_string(d.join("library.json")).unwrap(),
            old
        );
        let mut c = library_config(&d).unwrap();
        c.folders.push(PathBuf::from("F:\\more"));
        set_library_config(&d, &c).unwrap();
        let again = load(&d).unwrap();
        assert_eq!(again.folders.len(), 3);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_broken_file_is_said_and_never_written_over() {
        let d = tmp("broken");
        std::fs::write(d.join("library.json"), "{ not json").unwrap();
        assert_eq!(load(&d).unwrap_err().kind(), "value");
        assert!(!d.join("settings.json").exists());
        std::fs::write(d.join("settings.json"), "[1, 2").unwrap();
        assert_eq!(load(&d).unwrap_err().kind(), "value");
        assert!(set_library_config(&d, &Config::default()).is_err());
        assert_eq!(
            std::fs::read_to_string(d.join("settings.json")).unwrap(),
            "[1, 2"
        );
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_patch_changes_only_what_it_names() {
        let d = tmp("patch");
        save(
            &d,
            &Settings {
                folders: vec![PathBuf::from("cheats")],
                output_folder: Some(PathBuf::from("released")),
                ..Settings::default()
            },
        )
        .unwrap();
        let p: Patch = serde_json::from_str(
            r#"{"author":"  Mine ","setupCompleted":true,"appMode":"player","theme":"dark","darkLeafStyle":"deepOlive","motion":"reduced"}"#,
        )
        .unwrap();
        let s = patch(&d, &p).unwrap();
        assert_eq!(s.author, "Mine");
        assert!(s.setup_completed);
        assert_eq!(s.app_mode, AppMode::Player);
        assert_eq!(s.theme, ThemeMode::Dark);
        assert_eq!(s.dark_leaf_style, DarkLeafStyle::DeepOlive);
        assert_eq!(s.motion, MotionMode::Reduced);
        assert_eq!(s.output_folder, Some(PathBuf::from("released")));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn keys_and_trust_work_without_tauri() {
        let d = tmp("keys");
        let keys = Keys::new(&d, Box::new(MemoryStore::default()));
        let mine = keys.create("Mine").unwrap();
        assert_eq!(key_rows(&keys, true).unwrap().len(), 1);
        let file = TrustFile::new(&d);
        let own_text = keys.export_public(&mine.key_id).unwrap();
        assert!(trust_add(&keys, &file, &own_text, None).is_err());
        let _ = std::fs::remove_dir_all(&d);
    }
}
