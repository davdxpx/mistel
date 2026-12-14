//! Managed Android Platform Tools installer: downloads the official archive from `dl.google.com`,
//! extracts `platform-tools/` safely into `<app_data_dir>/platform-tools`, and verifies `adb version`.

use std::collections::HashSet;
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use mncf::zip::Archive;
use serde::Serialize;

use super::adb::{self, Adb, Program, SHORT};

pub const MAX_DOWNLOAD_BYTES: usize = 64 * 1024 * 1024;
pub const MAX_UNPACKED_BYTES: usize = 256 * 1024 * 1024;
pub const MAX_ENTRIES: usize = 512;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InstallProgress {
    pub stage: &'static str,
    pub done_bytes: u64,
    pub total_bytes: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InstallResult {
    pub path: String,
    pub version: Option<String>,
}

/// Coordinates a single platform-tools installation and its cancellation signal.
#[derive(Default)]
pub struct InstallControl {
    active: AtomicBool,
    cancel: Arc<AtomicBool>,
}

pub struct InstallGuard<'a> {
    control: &'a InstallControl,
}

impl Drop for InstallGuard<'_> {
    fn drop(&mut self) {
        self.control.cancel.store(false, Ordering::SeqCst);
        self.control.active.store(false, Ordering::SeqCst);
    }
}

impl InstallControl {
    pub fn begin(&self) -> Result<(InstallGuard<'_>, Arc<AtomicBool>), String> {
        if self.active.swap(true, Ordering::SeqCst) {
            return Err("adb is already being installed".into());
        }
        self.cancel.store(false, Ordering::SeqCst);
        Ok((InstallGuard { control: self }, self.cancel.clone()))
    }

    pub fn request_cancel(&self) -> bool {
        if self.active.load(Ordering::SeqCst) {
            self.cancel.store(true, Ordering::SeqCst);
            true
        } else {
            false
        }
    }
}

/// Official Google Android Platform Tools download URL for `os`.
pub fn download_url(os: &str) -> Result<&'static str, String> {
    match os {
        "windows" => {
            Ok("https://dl.google.com/android/repository/platform-tools-latest-windows.zip")
        }
        "linux" => Ok("https://dl.google.com/android/repository/platform-tools-latest-linux.zip"),
        "macos" => Ok("https://dl.google.com/android/repository/platform-tools-latest-darwin.zip"),
        other => Err(format!(
            "Automatic adb installation is not supported on {other}"
        )),
    }
}

pub fn managed_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("platform-tools")
}

pub fn adb_exe_name(os: &str) -> &'static str {
    if os == "windows" {
        "adb.exe"
    } else {
        "adb"
    }
}

pub fn managed_adb_path(data_dir: &Path) -> PathBuf {
    managed_dir(data_dir).join(adb_exe_name(std::env::consts::OS))
}

fn required_files(os: &str) -> &'static [&'static str] {
    if os == "windows" {
        &["adb.exe", "AdbWinApi.dll", "AdbWinUsbApi.dll"]
    } else {
        &["adb"]
    }
}

/// Validates an archive entry name against traversal, drive prefixes, backslashes, and control characters.
fn validate_entry_name(name: &str) -> Result<(), String> {
    if name.is_empty()
        || name.starts_with('/')
        || name.contains('\\')
        || name.contains('\0')
        || name.contains(':')
    {
        return Err(format!("unsafe archive entry path: {name:?}"));
    }
    for part in name.split('/') {
        if part == ".." || part == "." {
            return Err(format!("unsafe archive entry path: {name:?}"));
        }
    }
    Ok(())
}

/// Validates and converts a relative path under `platform-tools/` into a safe relative `PathBuf`.
fn safe_rel_path(rel: &str) -> Result<PathBuf, String> {
    let mut out = PathBuf::new();
    for part in rel.split('/') {
        if part.is_empty() || part == "." || part == ".." {
            return Err(format!("unsafe relative archive path: {rel:?}"));
        }
        out.push(part);
    }
    let valid = out.components().all(|c| matches!(c, Component::Normal(_)));
    if !valid || out.as_os_str().is_empty() {
        return Err(format!("unsafe relative archive path: {rel:?}"));
    }
    Ok(out)
}

#[cfg(unix)]
fn set_unix_permissions(path: &Path, rel: &Path) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    let is_exec = rel.components().count() == 1
        && path
            .extension()
            .is_none_or(|e| e == "sh" || e == "so" || e == "dylib");
    let mode = if is_exec { 0o755 } else { 0o644 };
    fs::set_permissions(path, fs::Permissions::from_mode(mode))
        .map_err(|e| format!("could not set permissions on {}: {e}", path.display()))
}

#[cfg(not(unix))]
fn set_unix_permissions(_path: &Path, _rel: &Path) -> Result<(), String> {
    Ok(())
}

fn check_cancelled(cancel: &AtomicBool) -> Result<(), String> {
    if cancel.load(Ordering::Relaxed) {
        Err("adb installation was cancelled".into())
    } else {
        Ok(())
    }
}

/// Extracts `platform-tools/` entries from `zip_bytes` into `staging` with strict path and size checks.
pub fn extract_zip_with_limits(
    zip_bytes: &[u8],
    staging: &Path,
    os: &str,
    max_entries: usize,
    max_unpacked: usize,
    cancel: &AtomicBool,
    on_progress: &dyn Fn(InstallProgress),
) -> Result<(), String> {
    let archive =
        Archive::open(zip_bytes).map_err(|e| format!("invalid platform-tools archive: {}", e.0))?;
    let mut seen: HashSet<PathBuf> = HashSet::new();
    let mut budget = max_unpacked;
    let mut extracted_count = 0usize;
    let mut done_bytes = 0u64;

    let total_unpacked: u64 = archive
        .entries
        .iter()
        .filter(|e| !e.name.ends_with('/') && e.name.starts_with("platform-tools/"))
        .map(|e| e.size)
        .sum();

    for entry in &archive.entries {
        check_cancelled(cancel)?;
        validate_entry_name(&entry.name)?;
        if entry.name.ends_with('/') || entry.name == "platform-tools" {
            continue;
        }
        let Some(rel_str) = entry.name.strip_prefix("platform-tools/") else {
            continue;
        };
        if rel_str.is_empty() {
            continue;
        }
        let rel = safe_rel_path(rel_str)?;
        if !seen.insert(rel.clone()) {
            return Err(format!("duplicate archive entry: {}", rel.display()));
        }
        extracted_count += 1;
        if extracted_count > max_entries {
            return Err(format!(
                "platform-tools archive has more than {max_entries} entries"
            ));
        }
        if !entry.readable() {
            return Err(format!(
                "unsupported or encrypted entry in archive: {}",
                entry.name
            ));
        }
        let data = archive
            .read(entry, budget.saturating_add(1))
            .map_err(|e| format!("could not read {} from archive: {}", entry.name, e.0))?;
        if data.len() > budget {
            return Err(format!(
                "platform-tools archive unpacks to more than {max_unpacked} bytes"
            ));
        }
        budget -= data.len();

        let dest = staging.join(&rel);
        if let Some(parent) = dest.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("could not create {}: {e}", parent.display()))?;
        }
        fs::write(&dest, &data).map_err(|e| format!("could not write {}: {e}", dest.display()))?;
        set_unix_permissions(&dest, &rel)?;

        done_bytes += data.len() as u64;
        on_progress(InstallProgress {
            stage: "extracting",
            done_bytes,
            total_bytes: Some(total_unpacked),
        });
    }

    verify_required_files(staging, os)
}

pub fn verify_required_files(dir: &Path, os: &str) -> Result<(), String> {
    for name in required_files(os) {
        let p = dir.join(name);
        if !p.is_file() {
            return Err(format!(
                "platform-tools archive is missing required file {name}"
            ));
        }
    }
    Ok(())
}

fn kill_managed(dir: &Path) {
    let exe = dir.join(adb_exe_name(std::env::consts::OS));
    if exe.is_file() {
        let _ = Program(exe).run(&["kill-server"], None, SHORT);
        if cfg!(windows) {
            std::thread::sleep(Duration::from_millis(150));
        }
    }
}

fn rename_with_retry(from: &Path, to: &Path) -> std::io::Result<()> {
    let mut last_err = None;
    for attempt in 0..5 {
        match fs::rename(from, to) {
            Ok(()) => return Ok(()),
            Err(e) => {
                last_err = Some(e);
                if attempt < 4 {
                    std::thread::sleep(Duration::from_millis(100));
                }
            }
        }
    }
    Err(last_err.expect("at least one attempt"))
}

/// Replaces `target` with `staging` atomically, killing an existing managed `adb` server first.
pub fn swap_staging(
    staging: &Path,
    target: &Path,
    kill_existing: &dyn Fn(&Path),
) -> Result<(), String> {
    let backup = target.with_file_name(format!("platform-tools.old-{}", std::process::id()));
    if backup.exists() {
        let _ = fs::remove_dir_all(&backup);
    }
    let had_target = target.exists();
    if had_target {
        kill_existing(target);
        rename_with_retry(target, &backup).map_err(|e| {
            format!(
                "could not move existing platform-tools aside (close any process using adb and try again): {e}"
            )
        })?;
    }
    if let Err(e) = rename_with_retry(staging, target) {
        if had_target && backup.exists() {
            let _ = rename_with_retry(&backup, target);
        }
        return Err(format!(
            "could not install platform-tools into {}: {e}",
            target.display()
        ));
    }
    if had_target && backup.exists() {
        let _ = fs::remove_dir_all(&backup);
    }
    Ok(())
}

struct StagingDir(PathBuf);

impl Drop for StagingDir {
    fn drop(&mut self) {
        if self.0.exists() {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
}

/// Downloads the official platform-tools ZIP, extracts it into `<data_dir>/platform-tools`, and verifies `adb version`.
pub async fn install_platform_tools(
    data_dir: &Path,
    cancel: &AtomicBool,
    on_progress: impl Fn(InstallProgress) + Send + Sync,
) -> Result<InstallResult, String> {
    check_cancelled(cancel)?;
    let os = std::env::consts::OS;
    let url = download_url(os)?;
    if !url.starts_with("https://dl.google.com/") {
        return Err("refusing non-Google platform-tools URL".into());
    }

    if rustls::crypto::CryptoProvider::get_default().is_none() {
        // Matches tauri-plugin-updater's ring provider in Cargo.lock without adding aws-lc-rs.
        #[allow(deprecated)]
        let _ = rustls::crypto::ring::default_provider().install_default();
    }

    let client = reqwest::Client::builder()
        .https_only(true)
        .timeout(Duration::from_secs(120))
        .build()
        .map_err(|e| format!("could not start HTTPS client: {e}"))?;

    let mut response = client
        .get(url)
        .send()
        .await
        .map_err(|e| format!("could not download platform-tools: {e}"))?;
    if !response.status().is_success() {
        return Err(format!(
            "platform-tools download failed with status {}",
            response.status()
        ));
    }

    let total_bytes = response.content_length();
    if let Some(len) = total_bytes {
        if len > MAX_DOWNLOAD_BYTES as u64 {
            return Err(format!(
                "platform-tools download ({len} bytes) exceeds {MAX_DOWNLOAD_BYTES} bytes"
            ));
        }
    }

    let mut zip_bytes = Vec::with_capacity(
        total_bytes
            .and_then(|n| usize::try_from(n).ok())
            .unwrap_or(0)
            .min(MAX_DOWNLOAD_BYTES),
    );
    let mut last_emit = Instant::now() - Duration::from_secs(1);
    on_progress(InstallProgress {
        stage: "downloading",
        done_bytes: 0,
        total_bytes,
    });

    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|e| format!("download interrupted: {e}"))?
    {
        check_cancelled(cancel)?;
        if zip_bytes.len() + chunk.len() > MAX_DOWNLOAD_BYTES {
            return Err(format!(
                "platform-tools download exceeds {MAX_DOWNLOAD_BYTES} bytes"
            ));
        }
        zip_bytes.extend_from_slice(&chunk);
        if last_emit.elapsed() >= Duration::from_millis(60) {
            on_progress(InstallProgress {
                stage: "downloading",
                done_bytes: zip_bytes.len() as u64,
                total_bytes,
            });
            last_emit = Instant::now();
        }
    }
    on_progress(InstallProgress {
        stage: "downloading",
        done_bytes: zip_bytes.len() as u64,
        total_bytes: total_bytes.or(Some(zip_bytes.len() as u64)),
    });

    check_cancelled(cancel)?;
    fs::create_dir_all(data_dir)
        .map_err(|e| format!("could not create {}: {e}", data_dir.display()))?;

    let staging =
        StagingDir(data_dir.join(format!("platform-tools.staging-{}", std::process::id())));
    if staging.0.exists() {
        let _ = fs::remove_dir_all(&staging.0);
    }
    fs::create_dir_all(&staging.0).map_err(|e| {
        format!(
            "could not create staging folder {}: {e}",
            staging.0.display()
        )
    })?;

    extract_zip_with_limits(
        &zip_bytes,
        &staging.0,
        os,
        MAX_ENTRIES,
        MAX_UNPACKED_BYTES,
        cancel,
        &on_progress,
    )?;

    check_cancelled(cancel)?;
    let target = managed_dir(data_dir);
    swap_staging(&staging.0, &target, &kill_managed)?;

    on_progress(InstallProgress {
        stage: "verifying",
        done_bytes: 0,
        total_bytes: None,
    });
    let adb_path = managed_adb_path(data_dir);
    let program = Program(adb_path.clone());
    let out = program.run(&["version"], None, SHORT)?;
    if !out.ok {
        return Err(format!("installed adb did not run cleanly: {}", out.why()));
    }
    let version = adb::parse_version(&out.text());

    Ok(InstallResult {
        path: adb_path.display().to_string(),
        version,
    })
}

/// Blocking wrapper around [`install_platform_tools`] for non-Tokio UI worker threads.
pub fn install_platform_tools_blocking(
    data_dir: &Path,
    cancel: &AtomicBool,
    on_progress: impl Fn(InstallProgress) + Send + Sync,
) -> Result<InstallResult, String> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| format!("could not start async runtime: {e}"))?;
    rt.block_on(install_platform_tools(data_dir, cancel, on_progress))
}

/// Removes Mistel's managed platform-tools installation, stopping any running managed `adb` server first.
pub fn uninstall_managed(data_dir: &Path) -> Result<(), String> {
    let dir = managed_dir(data_dir);
    if !dir.exists() {
        return Ok(());
    }
    kill_managed(&dir);
    fs::remove_dir_all(&dir).map_err(|e| format!("could not remove {}: {e}", dir.display()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use mncf::zip::write_stored;
    use std::sync::atomic::AtomicU64;

    fn temp_dir(label: &str) -> PathBuf {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "mistel-adb-install-test-{label}-{}-{n}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn download_url_matches_official_google_hosts() {
        for os in ["windows", "linux", "macos"] {
            let url = download_url(os).unwrap();
            assert!(
                url.starts_with("https://dl.google.com/android/repository/platform-tools-latest-")
            );
            assert!(url.ends_with(".zip"));
        }
        assert!(download_url("freebsd").is_err());
    }

    #[test]
    fn extracts_valid_windows_and_linux_layouts() {
        let win_zip = write_stored(&[
            ("other/ignored.txt", b"ignore me"),
            ("platform-tools/adb.exe", b"fake-adb-exe"),
            ("platform-tools/AdbWinApi.dll", b"fake-dll-1"),
            ("platform-tools/AdbWinUsbApi.dll", b"fake-dll-2"),
            ("platform-tools/lib/notice.txt", b"ok"),
        ]);
        let win_dir = temp_dir("win-ok");
        let cancel = AtomicBool::new(false);
        extract_zip_with_limits(
            &win_zip,
            &win_dir,
            "windows",
            MAX_ENTRIES,
            MAX_UNPACKED_BYTES,
            &cancel,
            &|_| {},
        )
        .unwrap();
        assert!(win_dir.join("adb.exe").is_file());
        assert!(win_dir.join("AdbWinApi.dll").is_file());
        assert!(win_dir.join("AdbWinUsbApi.dll").is_file());
        assert!(win_dir.join("lib").join("notice.txt").is_file());
        assert!(!win_dir.join("ignored.txt").exists());
        let _ = fs::remove_dir_all(&win_dir);

        let lin_zip = write_stored(&[("platform-tools/adb", b"fake-adb-bin")]);
        let lin_dir = temp_dir("lin-ok");
        extract_zip_with_limits(
            &lin_zip,
            &lin_dir,
            "linux",
            MAX_ENTRIES,
            MAX_UNPACKED_BYTES,
            &cancel,
            &|_| {},
        )
        .unwrap();
        assert!(lin_dir.join("adb").is_file());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(lin_dir.join("adb"))
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o755);
        }
        let _ = fs::remove_dir_all(&lin_dir);
    }

    #[test]
    fn rejects_path_traversal_and_unsafe_entries() {
        let cancel = AtomicBool::new(false);
        for bad_name in [
            "../evil",
            "platform-tools/../../evil",
            "/etc/passwd",
            "platform-tools\\adb.exe",
            "C:adb.exe",
        ] {
            let zip = write_stored(&[(bad_name, b"bad"), ("platform-tools/adb", b"ok")]);
            let dir = temp_dir("traversal");
            let err = extract_zip_with_limits(
                &zip,
                &dir,
                "linux",
                MAX_ENTRIES,
                MAX_UNPACKED_BYTES,
                &cancel,
                &|_| {},
            )
            .unwrap_err();
            assert!(err.contains("unsafe"), "{bad_name}: {err}");
            let _ = fs::remove_dir_all(&dir);
        }
    }

    #[test]
    fn rejects_missing_required_binaries() {
        let cancel = AtomicBool::new(false);
        let missing_dll = write_stored(&[
            ("platform-tools/adb.exe", b"exe"),
            ("platform-tools/AdbWinUsbApi.dll", b"dll2"),
        ]);
        let dir = temp_dir("missing-dll");
        let err = extract_zip_with_limits(
            &missing_dll,
            &dir,
            "windows",
            MAX_ENTRIES,
            MAX_UNPACKED_BYTES,
            &cancel,
            &|_| {},
        )
        .unwrap_err();
        assert!(err.contains("AdbWinApi.dll"), "{err}");
        let _ = fs::remove_dir_all(&dir);

        let empty_lin = write_stored(&[("platform-tools/fastboot", b"fb")]);
        let dir2 = temp_dir("missing-adb");
        let err2 = extract_zip_with_limits(
            &empty_lin,
            &dir2,
            "linux",
            MAX_ENTRIES,
            MAX_UNPACKED_BYTES,
            &cancel,
            &|_| {},
        )
        .unwrap_err();
        assert!(err2.contains("missing required file adb"), "{err2}");
        let _ = fs::remove_dir_all(&dir2);
    }

    #[test]
    fn enforces_entry_and_size_limits_and_cancellation() {
        let cancel = AtomicBool::new(false);
        let zip = write_stored(&[
            ("platform-tools/adb", b"123456"),
            ("platform-tools/fastboot", b"123456"),
        ]);
        let dir = temp_dir("limits");
        assert!(extract_zip_with_limits(&zip, &dir, "linux", 1, 1024, &cancel, &|_| {}).is_err());
        assert!(extract_zip_with_limits(&zip, &dir, "linux", 10, 8, &cancel, &|_| {}).is_err());

        cancel.store(true, Ordering::SeqCst);
        let err =
            extract_zip_with_limits(&zip, &dir, "linux", 10, 1024, &cancel, &|_| {}).unwrap_err();
        assert!(err.contains("cancelled"), "{err}");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn atomic_swap_replaces_existing_directory() {
        let root = temp_dir("swap");
        let target = managed_dir(&root);
        let staging = root.join("platform-tools.staging");
        fs::create_dir_all(&target).unwrap();
        fs::write(target.join("old.txt"), b"old").unwrap();
        fs::create_dir_all(&staging).unwrap();
        fs::write(staging.join("adb.exe"), b"new").unwrap();

        let killed = AtomicBool::new(false);
        swap_staging(&staging, &target, &|_| {
            killed.store(true, Ordering::SeqCst);
        })
        .unwrap();

        assert!(killed.load(Ordering::SeqCst));
        assert!(!target.join("old.txt").exists());
        assert_eq!(fs::read(target.join("adb.exe")).unwrap(), b"new");
        assert!(!staging.exists());

        uninstall_managed(&root).unwrap();
        assert!(!target.exists());
        let _ = fs::remove_dir_all(&root);
    }
}
