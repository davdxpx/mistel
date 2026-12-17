//! Native app updater for Mistel (`reqwest` + `minisign-verify`).
//!
//! Fetches release manifests (`latest.json` or beta channel) over HTTPS, verifies release
//! installers against the offline-held maintainer minisign public key, and tracks download
//! progress with cancellation support.

use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use minisign::SecretKeyBox;
use minisign_verify::{PublicKey, Signature};
use serde::{Deserialize, Serialize};

use crate::settings::UpdateChannel;

/// Maintainer offline minisign public key matching Mistel releases.
pub const DEFAULT_UPDATE_PUBKEY: &str =
    "dW50cnVzdGVkIGNvbW1lbnQ6IG1pbmlzaWduIHB1YmxpYyBrZXk6IDhFQjhCRDI2OTI5OTY0REYKUldUZlpKbVNKcjI0anM5Q1FldFY5VjZvSkhPT3lWR1czem4vR21pRHkzamdFdElnREJhT0V5ZFQK";

/// Default stable release manifest URL.
pub const DEFAULT_STABLE_ENDPOINT: &str =
    "https://github.com/davdxpx/mistel/releases/latest/download/latest.json";

/// Default beta pre-release manifest URL.
pub const DEFAULT_BETA_ENDPOINT: &str =
    "https://github.com/davdxpx/mistel/releases/download/beta/latest.json";

const MAX_MANIFEST_BYTES: usize = 512 * 1024;
const MAX_INSTALLER_BYTES: usize = 512 * 1024 * 1024;

/// Per-platform download descriptor inside `latest.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlatformAsset {
    pub url: String,
    pub signature: String,
}

/// Update manifest compatible with Mistel's `update_manifest.py` output.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LatestManifest {
    pub version: String,
    #[serde(default)]
    pub notes: Option<String>,
    #[serde(default)]
    pub pub_date: Option<String>,
    #[serde(default)]
    pub platforms: BTreeMap<String, PlatformAsset>,
}

/// Result of checking for a newer Mistel release.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "camelCase")]
pub enum UpdateCheckResult {
    Off,
    Current,
    Available {
        version: String,
        notes: Option<String>,
        url: Option<String>,
        signature: Option<String>,
        platform_key: String,
    },
}

/// Live progress event emitted while downloading an installer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadProgress {
    pub done_bytes: u64,
    pub total_bytes: Option<u64>,
}

/// Guards against concurrent update downloads or installs.
#[derive(Default)]
pub struct UpdateInstallGuard {
    active: AtomicBool,
}

pub struct ActiveInstall<'a> {
    guard: &'a UpdateInstallGuard,
}

impl Drop for ActiveInstall<'_> {
    fn drop(&mut self) {
        self.guard.active.store(false, Ordering::SeqCst);
    }
}

impl UpdateInstallGuard {
    pub fn begin(&self) -> Result<ActiveInstall<'_>, String> {
        if self.active.swap(true, Ordering::SeqCst) {
            return Err("Mistel is installing an update already".into());
        }
        Ok(ActiveInstall { guard: self })
    }
}

/// Returns the platform lookup key used in `latest.json`.
pub fn current_platform_key(os: &str, arch: &str) -> String {
    let os_name = match os {
        "macos" => "darwin",
        other => other,
    };
    let arch_name = match arch {
        "x86" => "i686",
        other => other,
    };
    format!("{os_name}-{arch_name}")
}

/// Returns whether updates are enabled for `pubkey`.
pub fn is_enabled(pubkey: Option<&str>) -> bool {
    pubkey.is_some_and(|k| !k.trim().is_empty())
}

/// Returns the release manifest endpoint for `channel`.
pub fn endpoint_for_channel(channel: UpdateChannel) -> &'static str {
    match channel {
        UpdateChannel::Stable => DEFAULT_STABLE_ENDPOINT,
        UpdateChannel::Beta => DEFAULT_BETA_ENDPOINT,
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct ParsedVersion {
    nums: Vec<u64>,
    is_prerelease: bool,
    prerelease: String,
}

fn parse_version(raw: &str) -> Option<ParsedVersion> {
    let cleaned = raw.trim().trim_start_matches('v');
    if cleaned.is_empty() {
        return None;
    }
    let (core, pre) = match cleaned.split_once('-') {
        Some((a, b)) => (a, Some(b)),
        None => (cleaned, None),
    };
    let nums: Option<Vec<u64>> = core.split('.').map(|p| p.parse::<u64>().ok()).collect();
    let nums = nums?;
    if nums.is_empty() {
        return None;
    }
    Some(ParsedVersion {
        nums,
        is_prerelease: pre.is_some(),
        prerelease: pre.unwrap_or_default().to_string(),
    })
}

/// Returns `true` when `candidate` is strictly newer than `current`.
pub fn is_newer_version(current: &str, candidate: &str) -> Result<bool, String> {
    let cur =
        parse_version(current).ok_or_else(|| format!("Invalid current version: {current}"))?;
    let cand = parse_version(candidate)
        .ok_or_else(|| format!("Invalid candidate version: {candidate}"))?;
    let max_len = cur.nums.len().max(cand.nums.len());
    for i in 0..max_len {
        let a = *cur.nums.get(i).unwrap_or(&0);
        let b = *cand.nums.get(i).unwrap_or(&0);
        if b != a {
            return Ok(b > a);
        }
    }
    match (cur.is_prerelease, cand.is_prerelease) {
        (true, false) => Ok(true),
        (false, true) => Ok(false),
        (true, true) => Ok(cand.prerelease > cur.prerelease),
        (false, false) => Ok(false),
    }
}

fn decode_b64(input: &str) -> Result<Vec<u8>, String> {
    let filtered: Vec<u8> = input.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
    let val = |b: u8| -> Option<u8> {
        match b {
            b'A'..=b'Z' => Some(b - b'A'),
            b'a'..=b'z' => Some(b - b'a' + 26),
            b'0'..=b'9' => Some(b - b'0' + 52),
            b'+' => Some(62),
            b'/' => Some(63),
            _ => None,
        }
    };
    if !filtered.len().is_multiple_of(4) {
        return Err("Invalid base64 length".into());
    }
    let mut out = Vec::with_capacity((filtered.len() / 4) * 3);
    for chunk in filtered.as_chunks::<4>().0 {
        let a = val(chunk[0]).ok_or("Invalid base64 byte")?;
        let b = val(chunk[1]).ok_or("Invalid base64 byte")?;
        out.push((a << 2) | (b >> 4));
        if chunk[2] != b'=' {
            let c = val(chunk[2]).ok_or("Invalid base64 byte")?;
            out.push((b << 4) | (c >> 2));
            if chunk[3] != b'=' {
                let d = val(chunk[3]).ok_or("Invalid base64 byte")?;
                out.push((c << 6) | d);
            }
        }
    }
    Ok(out)
}

fn encode_b64(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((triple >> 18) & 0x3F) as usize] as char);
        out.push(TABLE[((triple >> 12) & 0x3F) as usize] as char);
        out.push(if chunk.len() > 1 {
            TABLE[((triple >> 6) & 0x3F) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[(triple & 0x3F) as usize] as char
        } else {
            '='
        });
    }
    out
}

/// Parses a minisign public key stored either as raw minisign text, base64-encoded minisign text,
/// or a single-line base64 key.
pub fn parse_minisign_pubkey(raw: &str) -> Result<PublicKey, String> {
    let trimmed = raw.trim();
    if trimmed.contains("untrusted comment:") {
        return PublicKey::decode(trimmed).map_err(|e| format!("Invalid minisign public key: {e}"));
    }
    if let Ok(decoded_bytes) = decode_b64(trimmed) {
        if let Ok(decoded_text) = std::str::from_utf8(&decoded_bytes) {
            if decoded_text.contains("untrusted comment:") || decoded_text.contains('\n') {
                if let Ok(pk) = PublicKey::decode(decoded_text) {
                    return Ok(pk);
                }
            }
        }
    }
    PublicKey::from_base64(trimmed).map_err(|e| format!("Invalid minisign public key: {e}"))
}

/// Parses a minisign signature stored either as raw `.sig` text or base64-encoded `.sig` text.
pub fn parse_minisign_signature(raw: &str) -> Result<Signature, String> {
    let trimmed = raw.trim();
    if trimmed.contains("untrusted comment:") || trimmed.contains('\n') {
        return Signature::decode(trimmed).map_err(|e| format!("Invalid minisign signature: {e}"));
    }
    let decoded_bytes = decode_b64(trimmed)?;
    let decoded_text = std::str::from_utf8(&decoded_bytes)
        .map_err(|_| "Invalid minisign signature encoding".to_string())?;
    Signature::decode(decoded_text).map_err(|e| format!("Invalid minisign signature: {e}"))
}

/// Verifies `payload` against a minisign `signature_text` and `pubkey_text`.
pub fn verify_minisign_payload(
    pubkey_text: &str,
    payload: &[u8],
    signature_text: &str,
) -> Result<(), String> {
    let pk = parse_minisign_pubkey(pubkey_text)?;
    let sig = parse_minisign_signature(signature_text)?;
    pk.verify(payload, &sig, false)
        .map_err(|e| format!("Update signature verification failed: {e}"))
}

/// Selects the matching platform asset from `manifest`, falling back from `os-arch` to `os`.
pub fn resolve_platform_asset<'a>(
    manifest: &'a LatestManifest,
    os: &str,
    arch: &str,
) -> (String, Option<&'a PlatformAsset>) {
    let key = current_platform_key(os, arch);
    if let Some(asset) = manifest.platforms.get(&key) {
        return (key, Some(asset));
    }
    let os_fallback = if os == "macos" { "darwin" } else { os };
    (key, manifest.platforms.get(os_fallback))
}

/// Evaluates an already-parsed manifest against `current_version` and the host OS/arch.
pub fn evaluate_manifest(
    manifest: &LatestManifest,
    current_version: &str,
    os: &str,
    arch: &str,
) -> Result<UpdateCheckResult, String> {
    if !is_newer_version(current_version, &manifest.version)? {
        return Ok(UpdateCheckResult::Current);
    }
    let (platform_key, asset) = resolve_platform_asset(manifest, os, arch);
    Ok(UpdateCheckResult::Available {
        version: manifest.version.clone(),
        notes: manifest.notes.clone(),
        url: asset.map(|a| a.url.clone()),
        signature: asset.map(|a| a.signature.clone()),
        platform_key,
    })
}

fn ensure_rustls_provider() {
    if rustls::crypto::CryptoProvider::get_default().is_none() {
        #[allow(deprecated)]
        let _ = rustls::crypto::ring::default_provider().install_default();
    }
}

/// Checks `endpoint` over HTTPS for a newer Mistel release.
pub async fn check_for_updates(
    endpoint: &str,
    pubkey: Option<&str>,
    current_version: &str,
) -> Result<UpdateCheckResult, String> {
    if !is_enabled(pubkey) {
        return Ok(UpdateCheckResult::Off);
    }
    if !endpoint.starts_with("https://") {
        return Err(format!("Refusing insecure update manifest URL: {endpoint}"));
    }
    ensure_rustls_provider();
    let client = reqwest::Client::builder()
        .https_only(true)
        .timeout(Duration::from_secs(20))
        .build()
        .map_err(|e| format!("Could not initialize HTTPS client: {e}"))?;

    let resp = client
        .get(endpoint)
        .header("User-Agent", "Mistel")
        .send()
        .await
        .map_err(|e| format!("Update check failed: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("Update server returned HTTP {}", resp.status()));
    }
    if let Some(len) = resp.content_length() {
        if len > MAX_MANIFEST_BYTES as u64 {
            return Err("Update manifest exceeded size limit".into());
        }
    }
    let bytes = resp
        .bytes()
        .await
        .map_err(|e| format!("Failed reading update manifest: {e}"))?;
    if bytes.len() > MAX_MANIFEST_BYTES {
        return Err("Update manifest exceeded size limit".into());
    }
    let manifest: LatestManifest =
        serde_json::from_slice(&bytes).map_err(|e| format!("Invalid update manifest JSON: {e}"))?;
    evaluate_manifest(
        &manifest,
        current_version,
        std::env::consts::OS,
        std::env::consts::ARCH,
    )
}

/// Blocking wrapper around [`check_for_updates`] for non-Tokio UI threads.
pub fn check_for_updates_blocking(
    endpoint: &str,
    pubkey: Option<&str>,
    current_version: &str,
) -> Result<UpdateCheckResult, String> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| format!("Could not start async runtime: {e}"))?;
    rt.block_on(check_for_updates(endpoint, pubkey, current_version))
}

/// Downloads an update installer over HTTPS, tracks progress, and verifies its minisign
/// signature before returning the verified payload bytes.
pub async fn download_and_verify(
    url: &str,
    pubkey: &str,
    signature: &str,
    cancel: Arc<AtomicBool>,
    on_progress: &(dyn Fn(DownloadProgress) + Send + Sync),
) -> Result<Vec<u8>, String> {
    if !url.starts_with("https://") {
        return Err(format!("Refusing insecure update download URL: {url}"));
    }
    ensure_rustls_provider();
    let client = reqwest::Client::builder()
        .https_only(true)
        .timeout(Duration::from_secs(600))
        .build()
        .map_err(|e| format!("Could not initialize HTTPS client: {e}"))?;

    let mut resp = client
        .get(url)
        .header("User-Agent", "Mistel")
        .send()
        .await
        .map_err(|e| format!("Update download failed: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("Update download returned HTTP {}", resp.status()));
    }
    let total_bytes = resp.content_length();
    if let Some(len) = total_bytes {
        if len > MAX_INSTALLER_BYTES as u64 {
            return Err("Update installer exceeds 512 MB limit".into());
        }
    }

    let mut buf = Vec::with_capacity(
        total_bytes
            .and_then(|n| usize::try_from(n).ok())
            .unwrap_or(0)
            .min(MAX_INSTALLER_BYTES),
    );
    let mut last_emit = Instant::now() - Duration::from_secs(1);
    on_progress(DownloadProgress {
        done_bytes: 0,
        total_bytes,
    });

    while let Some(chunk) = resp
        .chunk()
        .await
        .map_err(|e| format!("Update download interrupted: {e}"))?
    {
        if cancel.load(Ordering::Relaxed) {
            return Err("Update download cancelled".into());
        }
        if buf.len() + chunk.len() > MAX_INSTALLER_BYTES {
            return Err("Update installer exceeded 512 MB limit".into());
        }
        buf.extend_from_slice(&chunk);
        if last_emit.elapsed() >= Duration::from_millis(80) {
            on_progress(DownloadProgress {
                done_bytes: buf.len() as u64,
                total_bytes,
            });
            last_emit = Instant::now();
        }
    }
    on_progress(DownloadProgress {
        done_bytes: buf.len() as u64,
        total_bytes: total_bytes.or(Some(buf.len() as u64)),
    });

    verify_minisign_payload(pubkey, &buf, signature)?;
    Ok(buf)
}

/// Blocking wrapper around [`download_and_verify`] for non-Tokio UI worker threads.
pub fn download_and_verify_blocking(
    url: &str,
    pubkey: &str,
    signature: &str,
    cancel: Arc<AtomicBool>,
    on_progress: &(dyn Fn(DownloadProgress) + Send + Sync),
) -> Result<Vec<u8>, String> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| format!("Could not start async runtime: {e}"))?;
    rt.block_on(download_and_verify(
        url,
        pubkey,
        signature,
        cancel,
        on_progress,
    ))
}

/// Validates that an update filename extracted from a manifest URL has no traversal or control chars.
pub fn is_safe_update_filename(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('.')
        && !name.contains('/')
        && !name.contains('\\')
        && !name.contains("..")
        && !name.chars().any(char::is_control)
}

/// Returns the folder of an installed Mistel (`exe`'s folder when the Windows installer put an `uninstall.exe`
/// beside it), where an update can replace the files in place. Portable and Linux copies return `None`.
pub fn installed_dir(exe: &Path) -> Option<PathBuf> {
    let dir = exe.parent()?;
    dir.join("uninstall.exe")
        .is_file()
        .then(|| dir.to_path_buf())
}

/// Whether `path` is the NSIS setup.exe that knows the silent in-place update mode.
pub fn is_setup_exe(path: &Path) -> bool {
    path.file_name()
        .map(|n| {
            n.to_string_lossy()
                .to_ascii_lowercase()
                .ends_with("-setup.exe")
        })
        .unwrap_or(false)
}

/// Installer arguments for an in-place update: no window, wait for `pid` (the running app) to quit, install into
/// `dir`, start Mistel again. NSIS wants `/D=` last and unquoted, even with spaces, so the whole line is passed raw.
pub fn silent_update_args(pid: u32, dir: &Path) -> std::ffi::OsString {
    let mut args = std::ffi::OsString::from(format!("/S /UPDATE={pid} /D="));
    args.push(dir.as_os_str());
    args
}

/// Starts the verified `installer` in silent update mode for the installed copy in `dir`. The caller quits right
/// after, so the installer can replace the program files and start the new version.
pub fn start_silent_update(installer: &Path, dir: &Path, pid: u32) -> Result<(), String> {
    if !installer.is_file() || !is_setup_exe(installer) {
        return Err(format!("Not a Mistel setup.exe: {}", installer.display()));
    }
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        // The installer must outlive the app that starts it.
        const DETACHED_PROCESS: u32 = 0x0000_0008;
        const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
        Command::new(installer)
            .raw_arg(silent_update_args(pid, dir))
            .creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP)
            .spawn()
            .map(|_| ())
            .map_err(|e| format!("Could not start the update: {e}"))
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (dir, pid);
        Err("In-place updates use the Windows installer".into())
    }
}

/// Launches a verified update installer or reveals archive bundles in the OS file manager.
pub fn launch_verified_update(path: &Path) -> Result<String, String> {
    if !path.is_file() {
        return Err(format!("Update file not found: {}", path.display()));
    }
    if path.components().any(|c| matches!(c, Component::ParentDir)) {
        return Err(format!("Refusing unsafe update path: {}", path.display()));
    }

    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();

    #[cfg(target_os = "windows")]
    {
        if name.ends_with(".exe") {
            Command::new(path)
                .spawn()
                .map_err(|e| format!("Could not launch installer: {e}"))?;
            return Ok(format!("Launched installer: {}", path.display()));
        }
        if name.ends_with(".msi") {
            Command::new("msiexec")
                .arg("/i")
                .arg(path)
                .spawn()
                .map_err(|e| format!("Could not launch MSI installer: {e}"))?;
            return Ok(format!("Launched MSI installer: {}", path.display()));
        }
        Command::new("explorer")
            .arg(format!("/select,{}", path.display()))
            .spawn()
            .map_err(|e| format!("Could not reveal update archive: {e}"))?;
        Ok(format!("Revealed update archive: {}", path.display()))
    }

    #[cfg(not(target_os = "windows"))]
    {
        if name.ends_with(".appimage") {
            use std::os::unix::fs::PermissionsExt;
            let mut perms = std::fs::metadata(path)
                .map_err(|e| e.to_string())?
                .permissions();
            perms.set_mode(0o755);
            std::fs::set_permissions(path, perms).map_err(|e| e.to_string())?;
            Command::new(path)
                .spawn()
                .map_err(|e| format!("Could not launch AppImage: {e}"))?;
            return Ok(format!("Launched AppImage: {}", path.display()));
        }
        let target_dir = path.parent().unwrap_or(path);
        match Command::new("xdg-open").arg(target_dir).spawn() {
            Ok(_) => Ok(format!("Opened update folder: {}", target_dir.display())),
            Err(e) => Err(format!(
                "Install the verified package from {} (could not open file manager: {e})",
                path.display()
            )),
        }
    }
}

/// Decrypted maintainer secret key used for offline update signing (`mistel update sign`).
pub struct UpdateSigningKey(minisign::SecretKey);

/// Summary returned by [`sign_release_dir`] after signing installers and writing `latest.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SignedReleaseSummary {
    pub tag: String,
    pub version: String,
    pub manifest_path: PathBuf,
    pub signed_files: Vec<String>,
    pub platforms: Vec<String>,
}

/// Ordered candidate locations checked when `--key` is omitted on `mistel update sign`.
pub fn default_update_key_candidates() -> Vec<PathBuf> {
    let mut out = Vec::new();
    if let Ok(env_key) = std::env::var("MISTEL_UPDATE_KEY") {
        let trimmed = env_key.trim();
        if !trimmed.is_empty() {
            out.push(PathBuf::from(trimmed));
        }
    }
    if let Some(home) = dirs::home_dir() {
        out.push(home.join(".mistel").join("updater.key"));
        out.push(home.join(".tauri").join("mistel-updater.key"));
    }
    out
}

/// Parses either standard minisign secret-key box text or base64-wrapped updater secret-key text
/// and decrypts it with `password`.
pub fn load_update_signing_key(
    raw: &str,
    password: Option<String>,
) -> Result<UpdateSigningKey, String> {
    let trimmed = raw.trim();
    let box_text = if trimmed.contains("untrusted comment:") || trimmed.contains('\n') {
        trimmed.to_string()
    } else {
        let bytes = decode_b64(trimmed)?;
        String::from_utf8(bytes).map_err(|_| "Invalid secret key UTF-8 encoding".to_string())?
    };
    let sk_box = SecretKeyBox::from_string(&box_text)
        .map_err(|e| format!("Invalid minisign secret key: {e}"))?;
    let sk = sk_box
        .into_secret_key(password)
        .map_err(|e| format!("Could not unlock update signing key: {e}"))?;
    Ok(UpdateSigningKey(sk))
}

/// Signs raw installer bytes and returns base64-encoded minisign `.sig` contents compatible with
/// both Mistel's native updater and legacy `0.2.0` clients.
pub fn sign_update_bytes(
    key: &UpdateSigningKey,
    file_name: &str,
    version: &str,
    data: &[u8],
) -> Result<String, String> {
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let trusted_comment = format!("timestamp:{ts}\tfile:{file_name}\tversion:{version}");
    let pk = minisign::PublicKey::from_secret_key(&key.0)
        .map_err(|e| format!("Could not derive public key from signing key: {e}"))?;
    let sig_box = minisign::sign(
        Some(&pk),
        &key.0,
        std::io::Cursor::new(data),
        Some(&trusted_comment),
        None,
    )
    .map_err(|e| format!("Could not sign {file_name}: {e}"))?;
    let sig_b64 = encode_b64(sig_box.into_string().as_bytes());
    let pk_text = pk
        .to_box()
        .map_err(|e| format!("Could not encode public key: {e}"))?
        .into_string();
    verify_minisign_payload(&pk_text, data, &sig_b64)?;
    Ok(sig_b64)
}

fn installer_kind_for_name(name: &str) -> Option<(&'static str, &'static str)> {
    const KINDS: &[(&str, &str, &str)] = &[
        ("-setup.exe", "windows", "nsis"),
        (".msi", "windows", "msi"),
        ("-portable.zip", "windows", "portable"),
        (".AppImage", "linux", "appimage"),
        (".deb", "linux", "deb"),
        (".rpm", "linux", "rpm"),
        ("-linux-x86_64.tar.gz", "linux", "tarball"),
        ("-linux-aarch64.tar.gz", "linux", "tarball"),
    ];
    let lower = name.to_ascii_lowercase();
    if lower.starts_with("mistel-") && (lower.ends_with(".zip") || lower.ends_with(".tar.gz")) {
        return None;
    }
    KINDS
        .iter()
        .find(|(suffix, _, _)| name.ends_with(suffix))
        .map(|(_, os, kind)| (*os, *kind))
}

fn installer_arch_for_name(name: &str) -> Result<&'static str, String> {
    let lower = name.to_ascii_lowercase();
    if lower.contains("aarch64") || lower.contains("arm64") {
        Ok("aarch64")
    } else if lower.contains("x64") || lower.contains("amd64") || lower.contains("x86_64") {
        Ok("x86_64")
    } else {
        Err(format!("{name}: no architecture in installer filename"))
    }
}

fn percent_encode_asset_name(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    for byte in name.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

fn format_utc_rfc3339(secs: u64) -> String {
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    let hour = rem / 3600;
    let min = (rem % 3600) / 60;
    let sec = rem % 60;

    // Howard Hinnant's civil-from-days algorithm (UTC).
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = y + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{min:02}:{sec:02}Z")
}

/// Signs every Mistel installer archive/binary inside `dir`, writes `.sig` files beside each
/// installer, and generates `latest.json` for `tag` (`app-vX.Y.Z`) under `repo`.
pub fn sign_release_dir(
    dir: &Path,
    tag: &str,
    repo: &str,
    key: &UpdateSigningKey,
) -> Result<SignedReleaseSummary, String> {
    if !dir.is_dir() {
        return Err(format!("Release folder does not exist: {}", dir.display()));
    }
    let trimmed_tag = tag.trim();
    if !trimmed_tag.starts_with("app-v") || trimmed_tag.len() <= 5 {
        return Err(format!(
            "Tag must start with `app-v` followed by a version (got {trimmed_tag:?})"
        ));
    }
    let version = trimmed_tag.trim_start_matches("app-v").to_string();

    let mut entries: Vec<(PathBuf, String, &'static str, &'static str)> = Vec::new();
    let rd =
        std::fs::read_dir(dir).map_err(|e| format!("Could not read {}: {e}", dir.display()))?;
    for entry in rd.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let Some(name) = path
            .file_name()
            .and_then(|n| n.to_str())
            .map(str::to_string)
        else {
            continue;
        };
        if let Some((os, kind)) = installer_kind_for_name(&name) {
            entries.push((path, name, os, kind));
        }
    }
    entries.sort_by(|a, b| a.1.cmp(&b.1));
    if entries.is_empty() {
        return Err(format!(
            "No signable Mistel installers found in {}",
            dir.display()
        ));
    }

    let mut platforms = BTreeMap::new();
    let mut plain_candidates: BTreeMap<
        (String, &'static str),
        BTreeMap<&'static str, PlatformAsset>,
    > = BTreeMap::new();
    let mut signed_files = Vec::new();

    for (path, name, os, kind) in entries {
        let arch = installer_arch_for_name(&name)?;
        let bytes =
            std::fs::read(&path).map_err(|e| format!("Could not read {}: {e}", path.display()))?;
        let signature = sign_update_bytes(key, &name, &version, &bytes)?;
        let sig_path = path.with_file_name(format!("{name}.sig"));
        std::fs::write(&sig_path, format!("{signature}\n"))
            .map_err(|e| format!("Could not write {}: {e}", sig_path.display()))?;

        let asset = PlatformAsset {
            signature,
            url: format!(
                "https://github.com/{repo}/releases/download/{trimmed_tag}/{}",
                percent_encode_asset_name(&name)
            ),
        };
        let target = format!("{os}-{arch}");
        platforms.insert(format!("{target}-{kind}"), asset.clone());
        plain_candidates
            .entry((target, os))
            .or_default()
            .insert(kind, asset);
        signed_files.push(name);
    }

    for ((target, os), by_kind) in plain_candidates {
        let order: &[&str] = match os {
            "windows" => &["nsis", "portable", "msi"],
            "linux" => &["appimage", "deb", "tarball", "rpm"],
            _ => &[],
        };
        for &pref in order {
            if let Some(asset) = by_kind.get(pref) {
                platforms.insert(target, asset.clone());
                break;
            }
        }
    }

    let now_secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let manifest = LatestManifest {
        version: version.clone(),
        notes: Some(format!(
            "https://github.com/{repo}/releases/tag/{trimmed_tag}"
        )),
        pub_date: Some(format_utc_rfc3339(now_secs)),
        platforms,
    };
    let mut json = serde_json::to_string_pretty(&manifest)
        .map_err(|e| format!("Could not serialize latest.json: {e}"))?;
    json.push('\n');
    let manifest_path = dir.join("latest.json");
    std::fs::write(&manifest_path, json.as_bytes())
        .map_err(|e| format!("Could not write {}: {e}", manifest_path.display()))?;

    let platform_keys = manifest.platforms.keys().cloned().collect();
    Ok(SignedReleaseSummary {
        tag: trimmed_tag.to_string(),
        version,
        manifest_path,
        signed_files,
        platforms: platform_keys,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_pubkey_parses_cleanly() {
        assert!(is_enabled(Some(DEFAULT_UPDATE_PUBKEY)));
        assert!(!is_enabled(None));
        assert!(!is_enabled(Some("   ")));
        parse_minisign_pubkey(DEFAULT_UPDATE_PUBKEY).expect("valid embedded minisign key");
    }

    #[test]
    fn version_comparison_handles_semver_and_prerelease() {
        assert!(is_newer_version("0.2.0", "0.2.1").unwrap());
        assert!(is_newer_version("0.2.0", "v0.10.0").unwrap());
        assert!(is_newer_version("0.2.0-rc1", "0.2.0").unwrap());
        assert!(!is_newer_version("0.2.0", "0.2.0").unwrap());
        assert!(!is_newer_version("0.2.0", "0.2.0-beta1").unwrap());
        assert!(!is_newer_version("0.3.0", "0.2.9").unwrap());
        assert!(is_newer_version("bad", "0.2.0").is_err());
    }

    #[test]
    fn manifest_evaluation_selects_matching_platform() {
        let json = r#"{
            "version": "0.3.0",
            "notes": "Native GPUI workbench",
            "platforms": {
                "windows-x86_64": { "url": "https://example.org/mistel.exe", "signature": "sigA" },
                "linux-x86_64": { "url": "https://example.org/mistel.AppImage", "signature": "sigB" }
            }
        }"#;
        let m: LatestManifest = serde_json::from_str(json).unwrap();
        let res = evaluate_manifest(&m, "0.2.0", "windows", "x86_64").unwrap();
        match res {
            UpdateCheckResult::Available {
                version,
                notes,
                url,
                signature,
                platform_key,
            } => {
                assert_eq!(version, "0.3.0");
                assert_eq!(notes.as_deref(), Some("Native GPUI workbench"));
                assert_eq!(url.as_deref(), Some("https://example.org/mistel.exe"));
                assert_eq!(signature.as_deref(), Some("sigA"));
                assert_eq!(platform_key, "windows-x86_64");
            }
            other => panic!("unexpected result: {other:?}"),
        }
        assert_eq!(
            evaluate_manifest(&m, "0.3.0", "windows", "x86_64").unwrap(),
            UpdateCheckResult::Current
        );
    }

    #[test]
    fn minisign_verification_rejects_tampered_payload() {
        // Test vector from minisign-verify documentation
        let pubkey = "RWQf6LRCGA9i53mlYecO4IzT51TGPpvWucNSCh1CBM0QTaLn73Y7GFO3";
        let sig = "untrusted comment: signature from minisign secret key\n\
                   RUQf6LRCGA9i559r3g7V1qNyJDApGip8MfqcadIgT9CuhV3EMhHoN1mGTkUidF/z7SrlQgXdy8ofjb7bNJJylDOocrCo8KLzZwo=\n\
                   trusted comment: timestamp:1633700835\tfile:test\tprehashed\n\
                   wLMDjy9FLAuxZ3q4NlEvkgtyhrr0gtTu6KC4KBJdITbbOeAi1zBIYo0v4iTgt8jJpIidRJnp94ABQkJAgAooBQ==";
        verify_minisign_payload(pubkey, b"test", sig).expect("valid signature verifies");
        assert!(verify_minisign_payload(pubkey, b"tampered", sig).is_err());
        assert!(verify_minisign_payload(DEFAULT_UPDATE_PUBKEY, b"test", sig).is_err());
    }

    #[test]
    fn install_guard_allows_only_one_install_at_a_time() {
        let g = UpdateInstallGuard::default();
        let a = g.begin().unwrap();
        assert!(g.begin().is_err());
        drop(a);
        assert!(g.begin().is_ok());
    }

    #[test]
    fn update_filename_and_launch_guards_work() {
        assert!(is_safe_update_filename("Mistel_0.3.0_x64-setup.exe"));
        assert!(!is_safe_update_filename(""));
        assert!(!is_safe_update_filename(".hidden"));
        assert!(!is_safe_update_filename("../evil.exe"));
        assert!(!is_safe_update_filename("dir/file.exe"));
        assert!(!is_safe_update_filename("dir\\file.exe"));
        let missing = std::env::temp_dir().join("mistel-nonexistent-installer.exe");
        assert!(launch_verified_update(&missing).is_err());
    }

    #[test]
    fn in_place_update_needs_an_installed_copy_and_the_setup_exe() {
        let root = std::env::temp_dir().join(format!("mistel-inplace-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let dir = root.join("Some User").join("Mistel");
        std::fs::create_dir_all(&dir).unwrap();
        let exe = dir.join("mistel-app.exe");
        std::fs::write(&exe, b"app").unwrap();
        assert_eq!(
            installed_dir(&exe),
            None,
            "portable copy without uninstall.exe"
        );
        std::fs::write(dir.join("uninstall.exe"), b"uninstaller").unwrap();
        assert_eq!(installed_dir(&exe), Some(dir.clone()));

        assert!(is_setup_exe(Path::new("Mistel_0.3.2_x64-setup.exe")));
        assert!(is_setup_exe(Path::new("MISTEL_0.3.2_X64-SETUP.EXE")));
        assert!(!is_setup_exe(Path::new("Mistel_0.3.2_x64-portable.zip")));
        assert!(!is_setup_exe(Path::new("Mistel_0.3.2_amd64.deb")));

        // /D= comes last and unquoted, spaces included, as NSIS reads it.
        let args = silent_update_args(4242, &dir);
        let args = args.to_string_lossy();
        assert!(args.starts_with("/S /UPDATE=4242 /D="), "{args}");
        assert!(args.ends_with(&*dir.to_string_lossy()), "{args}");
        assert!(!args.contains('"'), "{args}");

        let portable = dir.join("Mistel_0.3.2_x64-portable.zip");
        std::fs::write(&portable, b"zip").unwrap();
        assert!(start_silent_update(&portable, &dir, 1).is_err());
        assert!(start_silent_update(&dir.join("Mistel_9_x64-setup.exe"), &dir, 1).is_err());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn offline_signing_signs_installers_and_writes_latest_manifest() {
        let kp = minisign::KeyPair::generate_encrypted_keypair(
            minisign::KeyAlgorithm::Ed25519,
            Some("test-pass".to_string()),
        )
        .unwrap();
        let sk_box = kp.sk.to_box(None).unwrap().into_string();
        let sk_wrapped = encode_b64(sk_box.as_bytes());
        let pk_box = kp.pk.to_box().unwrap().into_string();

        let _k1 = load_update_signing_key(&sk_box, Some("test-pass".to_string()))
            .expect("raw minisign key unlocks");
        let k2 = load_update_signing_key(&sk_wrapped, Some("test-pass".to_string()))
            .expect("base64-wrapped key unlocks");
        assert!(load_update_signing_key(&sk_wrapped, Some("wrong-pass".to_string())).is_err());

        let root = std::env::temp_dir().join(format!("mistel-sign-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();

        let setup = root.join("Mistel_0.3.0_x64-setup.exe");
        let portable = root.join("Mistel_0.3.0_x64-portable.zip");
        let deb = root.join("Mistel_0.3.0_amd64.deb");
        let linux_tar = root.join("Mistel_0.3.0-linux-x86_64.tar.gz");
        let cli_zip = root.join("mistel-0.3.0-windows-x86_64.zip");
        for (p, data) in [
            (&setup, b"setup-payload".as_slice()),
            (&portable, b"portable-payload".as_slice()),
            (&deb, b"deb-payload".as_slice()),
            (&linux_tar, b"tarball-payload".as_slice()),
            (&cli_zip, b"cli-zip-payload".as_slice()),
        ] {
            std::fs::write(p, data).unwrap();
        }

        let summary = sign_release_dir(&root, "app-v0.3.0", "davdxpx/mistel", &k2).unwrap();
        assert_eq!(summary.version, "0.3.0");
        assert_eq!(summary.signed_files.len(), 4);
        assert!(!cli_zip
            .with_file_name("mistel-0.3.0-windows-x86_64.zip.sig")
            .exists());

        let manifest_raw = std::fs::read_to_string(&summary.manifest_path).unwrap();
        let manifest: LatestManifest = serde_json::from_str(&manifest_raw).unwrap();
        assert_eq!(manifest.platforms.len(), 6);
        assert_eq!(
            manifest.platforms["windows-x86_64"].url,
            "https://github.com/davdxpx/mistel/releases/download/app-v0.3.0/Mistel_0.3.0_x64-setup.exe"
        );

        let setup_sig =
            std::fs::read_to_string(root.join("Mistel_0.3.0_x64-setup.exe.sig")).unwrap();
        verify_minisign_payload(&pk_box, b"setup-payload", &setup_sig)
            .expect("generated signature verifies cleanly");

        let _ = std::fs::remove_dir_all(&root);
    }
}
