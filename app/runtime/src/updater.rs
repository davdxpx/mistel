//! Native app updater for Mistel (`reqwest` + `minisign-verify`).
//!
//! Fetches release manifests (`latest.json` or beta channel) over HTTPS, verifies release
//! installers against the offline-held maintainer minisign public key, and tracks download
//! progress with cancellation support.

use std::collections::BTreeMap;
use std::path::{Component, Path};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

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
}
