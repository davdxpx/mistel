//! Pluggable lab execution backends for Android ADB test builds and local PC-native test targets.
//!
//! Keeps device/runtime discovery and push-target validation decoupled from Tauri so both `mistel-core` consumers
//! (desktop UI, `mistel`, MCP server) enforce the same safety contracts:
//! - Android ADB: strict allowlist for debuggable `dev.nxnative.android.test.peanuts` and
//!   `dev.nxnative.android.peanutsdev`; unconditional refusal of release `dev.nxnative.android.peanuts`.
//! - Desktop local: configurable local test targets with isolated `DM_SAVE` sandbox directories.

use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use mncf::signature::sha256_hex;
use serde::{Deserialize, Serialize};

use crate::error::{io_error, read, write_atomic, Error, Result};
use crate::project::is_forbidden_entry;
use crate::targets::{verify_artifact, UniversalVerifyReport};

/// Debuggable Peanuts Native test build package.
pub const ANDROID_TEST_BUILD: &str = "dev.nxnative.android.test.peanuts";
/// Debuggable Peanuts Native developer build package.
pub const ANDROID_DEV_BUILD: &str = "dev.nxnative.android.peanutsdev";
/// Release Peanuts Native package: unconditionally refused by Mistel automation and pushes.
pub const ANDROID_RELEASE_BUILD: &str = "dev.nxnative.android.peanuts";

/// Environment variable used by Peanuts Native and Mistel test runs to isolate saves.
pub const DM_SAVE_ENV: &str = "DM_SAVE";
/// Environment variable used by Peanuts Native to override picture aspect ratio in test runs.
pub const DM_VK_PICTURE_ASPECT_ENV: &str = "DM_VK_PICTURE_ASPECT";
/// Default duration in seconds for one smoke test aspect run.
pub const DEFAULT_SMOKE_SECONDS: u32 = 20;
/// Maximum allowed duration in seconds for one smoke test aspect run.
pub const MAX_SMOKE_SECONDS: u32 = 120;

const ADB_TIMEOUT: Duration = Duration::from_secs(5);
const ADB_TRANSFER_TIMEOUT: Duration = Duration::from_secs(30);
const ABOUT_CMD: &str =
    "echo \"maker=$(getprop ro.product.manufacturer)\"; echo \"model=$(getprop ro.product.model)\"; \
echo \"android=$(getprop ro.build.version.release)\"; \
for p in $(pm list packages dev.nxnative.android | cut -d: -f2); do echo \"pkg=$p\"; \
dumpsys package \"$p\" | grep -m2 -E \"versionName=|pkgFlags=\"; done";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum TargetKind {
    AndroidAdb,
    DesktopLocal,
}

/// Save-isolation contract enforced when launching a test target.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveIsolation {
    pub env_var: String,
    pub strategy: String,
    pub isolated: bool,
    pub save_path_hint: Option<String>,
}

impl SaveIsolation {
    pub fn android_dm_save() -> Self {
        Self {
            env_var: DM_SAVE_ENV.to_string(),
            strategy: "dm-save-copy".to_string(),
            isolated: true,
            save_path_hint: Some("files/saves-mistel/<title_id>".to_string()),
        }
    }

    pub fn desktop_sandbox(path: &Path) -> Self {
        Self {
            env_var: DM_SAVE_ENV.to_string(),
            strategy: "local-sandbox-copy".to_string(),
            isolated: true,
            save_path_hint: Some(path.display().to_string()),
        }
    }
}

/// One discovered lab target across any registered backend.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LabTarget {
    pub id: String,
    pub kind: TargetKind,
    pub label: String,
    pub target: String,
    pub serial: Option<String>,
    pub arch: String,
    pub usable: bool,
    pub reason: Option<String>,
    pub save_isolation: SaveIsolation,
    pub metadata: BTreeMap<String, String>,
}

/// Result of validating a target before pushing or running test payloads.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TargetValidation {
    pub target_id: String,
    pub kind: TargetKind,
    pub allowed: bool,
    pub save_isolation: SaveIsolation,
    pub note: String,
    /// True only when the target was found and checked on a device (or as a local runtime), not just allowlisted.
    #[serde(default)]
    pub checked_on_device: bool,
}

/// Aggregated discovery output across backends, including non-fatal diagnostics.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LabDiscoveryReport {
    pub targets: Vec<LabTarget>,
    pub diagnostics: Vec<String>,
}

/// Report produced after validating and pushing (or dry-running) an artifact to a lab target.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LabPushReport {
    pub ok: bool,
    pub target_id: String,
    pub kind: TargetKind,
    pub artifact_path: String,
    pub artifact_kind: String,
    pub sha256: String,
    pub bytes: usize,
    pub destination: String,
    pub dry_run: bool,
    pub pushed: bool,
    pub save_isolation: SaveIsolation,
    pub note: String,
}

/// One seed or prewarm file inspected or pulled from a lab target.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PulledSeedFile {
    pub name: String,
    pub remote_path: String,
    pub local_path: String,
    pub sha256: String,
    pub bytes: usize,
    /// `"pulled"`, `"skipped_unchanged"`, or `"planned"`.
    pub status: String,
}

/// Report produced when pulling `.seed` / `.keys` prewarm files from a lab target.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LabPullReport {
    pub ok: bool,
    pub target_id: String,
    pub kind: TargetKind,
    pub title_id: String,
    pub out_dir: String,
    pub dry_run: bool,
    pub files: Vec<PulledSeedFile>,
    pub pulled_count: usize,
    pub skipped_count: usize,
    pub note: String,
}

/// One log file pulled from a test-lab device or sandbox.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PulledLogFile {
    pub name: String,
    pub source: String,
    pub local_path: String,
    pub sha256: String,
    pub bytes: usize,
    pub status: String,
}

/// Structured report returned by [`LabRegistry::pull_logs`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LabLogsReport {
    pub ok: bool,
    pub target_id: String,
    pub kind: TargetKind,
    pub title_id: Option<String>,
    pub out_dir: String,
    pub dry_run: bool,
    pub logcat_path: Option<String>,
    pub game_log_path: Option<String>,
    pub files: Vec<PulledLogFile>,
    pub planned_commands: Vec<String>,
    pub warnings: Vec<String>,
}

/// Options controlling a safe [`LabRegistry::run_smoke`] session.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SmokeOptions {
    pub title_id: String,
    #[serde(default)]
    pub aspects: Vec<String>,
    #[serde(default)]
    pub seconds: u32,
    pub out_dir: Option<PathBuf>,
    #[serde(default)]
    pub dry_run: bool,
}

/// Metrics, log findings, and optional screenshot produced for one aspect pass in a smoke run.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SmokeAspectRun {
    pub aspect: String,
    pub started: bool,
    pub stopped: bool,
    pub duration_secs: u32,
    pub fps_samples: Vec<f64>,
    pub fps_avg: Option<f64>,
    pub fps_p1: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub temp_c_avg: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub temp_c_peak: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub power_w_avg: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cpu_frame_ms: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gpu_frame_ms: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ram_peak_mb: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ram_drift_mb_per_min: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub render_passes_avg: Option<f64>,
    pub missing_shaders: Vec<String>,
    pub error_lines: Vec<String>,
    pub screenshot_path: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub log_path: Option<PathBuf>,
    pub log_excerpt: Vec<String>,
}

/// Structured report returned by [`LabRegistry::run_smoke`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SmokeReport {
    pub ok: bool,
    pub target_id: String,
    pub title_id: String,
    pub dry_run: bool,
    pub save_isolated: bool,
    pub env_restored: bool,
    pub runs: Vec<SmokeAspectRun>,
    pub planned_commands: Vec<String>,
    pub warnings: Vec<String>,
}

/// Pluggable execution/target backend.
pub trait LabBackend: Send + Sync {
    fn kind(&self) -> TargetKind;
    fn name(&self) -> &'static str;
    fn discover(&self) -> (Vec<LabTarget>, Vec<String>);
    fn validate_push_target(&self, target_id: &str) -> Option<Result<TargetValidation>>;
    fn push_artifact(
        &self,
        target_id: &str,
        artifact_path: &Path,
        verify: &UniversalVerifyReport,
        bytes: &[u8],
        dry_run: bool,
    ) -> Option<Result<LabPushReport>>;
    fn pull_seeds(
        &self,
        target_id: &str,
        title_id: &str,
        out_dir: &Path,
        dry_run: bool,
    ) -> Option<Result<LabPullReport>>;
    fn pull_logs(
        &self,
        target_id: &str,
        title_id: Option<&str>,
        out_dir: &Path,
        lines: u32,
        dry_run: bool,
    ) -> Option<Result<LabLogsReport>>;
    fn run_smoke(&self, target_id: &str, opts: &SmokeOptions) -> Option<Result<SmokeReport>>;
}

/// Validates a 16-hex-character Switch Title ID and returns it in canonical uppercase form.
pub fn check_title_id(title_id: &str) -> Result<String> {
    let trimmed = title_id.trim();
    if trimmed.len() == 16 && trimmed.bytes().all(|b| b.is_ascii_hexdigit()) {
        Ok(trimmed.to_ascii_uppercase())
    } else {
        Err(Error::Value(format!("{title_id:?} is not a valid 16-digit hexadecimal title ID")))
    }
}

/// Validates a 16-hex-character Switch Title ID and returns it in canonical uppercase form.
pub fn validate_title_id(title_id: &str) -> Result<String> {
    check_title_id(title_id)
}

fn plain_device_name(name: &str) -> Result<&str> {
    if name.is_empty()
        || name.len() > 120
        || name.starts_with('.')
        || name.contains("..")
        || !name.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
    {
        return Err(Error::Value(format!("unsafe filename for target sandbox: {name:?}")));
    }
    Ok(name)
}

fn is_seed_file_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    (lower.ends_with(".seed") || lower.ends_with(".keys")) && plain_device_name(name).is_ok()
}

fn shell_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

/// Returns true only for the allowlisted debuggable Peanuts Native test/developer packages.
pub fn is_allowed_android_package(package: &str) -> bool {
    package == ANDROID_TEST_BUILD || package == ANDROID_DEV_BUILD
}

/// Enforces the strict Android package allowlist.
pub fn check_android_package(package: &str) -> Result<()> {
    if is_allowed_android_package(package) {
        Ok(())
    } else if package == ANDROID_RELEASE_BUILD {
        Err(Error::coded(
            "lab.release_refused",
            "Mistel sends nothing to the release build of Peanuts Native (dev.nxnative.android.peanuts)",
        ))
    } else {
        Err(Error::coded(
            "lab.not_allowlisted",
            format!("{package:?} is not an allowlisted Peanuts Native test or developer build"),
        ))
    }
}

/// Captured output of a subprocess invocation.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CommandOutput {
    pub ok: bool,
    pub stdout: Vec<u8>,
    pub stderr: String,
}

impl CommandOutput {
    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.stdout).replace("\r\n", "\n")
    }
}

/// Injectable command runner so `AndroidAdbBackend` can be tested deterministically without real devices.
pub trait CommandRunner: Send + Sync {
    fn run(
        &self,
        program: &Path,
        args: &[&str],
        stdin: Option<&[u8]>,
        timeout: Duration,
    ) -> std::result::Result<CommandOutput, String>;
}

const PIPE_DRAIN_GRACE: Duration = Duration::from_millis(250);

struct PipeCollector {
    buf: Arc<Mutex<Vec<u8>>>,
    done: Arc<AtomicBool>,
    handle: Option<std::thread::JoinHandle<()>>,
}

impl PipeCollector {
    fn spawn<R: Read + Send + 'static>(mut reader: R) -> Self {
        let buf = Arc::new(Mutex::new(Vec::new()));
        let done = Arc::new(AtomicBool::new(false));
        let buf_bg = Arc::clone(&buf);
        let done_bg = Arc::clone(&done);
        let handle = std::thread::spawn(move || {
            let mut chunk = [0u8; 4096];
            loop {
                match reader.read(&mut chunk) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        if let Ok(mut guard) = buf_bg.lock() {
                            guard.extend_from_slice(&chunk[..n]);
                        }
                    }
                }
            }
            done_bg.store(true, Ordering::Release);
        });
        Self { buf, done, handle: Some(handle) }
    }

    fn is_done(&self) -> bool {
        self.done.load(Ordering::Acquire)
    }

    fn take_output(mut self) -> Vec<u8> {
        if self.is_done() {
            if let Some(handle) = self.handle.take() {
                let _ = handle.join();
            }
        } else {
            // A detached grandchild (for example adb fork-server on Windows) may keep the write end open.
            drop(self.handle.take());
        }
        self.buf.lock().map(|g| g.clone()).unwrap_or_default()
    }
}

fn drain_pipes(out: PipeCollector, err: PipeCollector, grace: Duration) -> (Vec<u8>, Vec<u8>) {
    let deadline = Instant::now() + grace;
    while (!out.is_done() || !err.is_done()) && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(5));
    }
    (out.take_output(), err.take_output())
}

/// Production command runner with bounded timeout, safe `exec-in` stdin writer, and no console window on Windows.
#[derive(Debug, Default)]
pub struct SystemCommandRunner;

impl CommandRunner for SystemCommandRunner {
    fn run(
        &self,
        program: &Path,
        args: &[&str],
        stdin_data: Option<&[u8]>,
        timeout: Duration,
    ) -> std::result::Result<CommandOutput, String> {
        let mut cmd = Command::new(program);
        cmd.args(args)
            .stdin(if stdin_data.is_some() { Stdio::piped() } else { Stdio::null() })
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }
        let mut child = cmd.spawn().map_err(|e| format!("failed to start {}: {e}", program.display()))?;
        let mut writer = match (stdin_data, child.stdin.take()) {
            (Some(data), Some(mut stdin)) => {
                let data = data.to_vec();
                Some(std::thread::spawn(move || stdin.write_all(&data).map_err(|e| e.to_string())))
            }
            _ => None,
        };
        let out_collector = PipeCollector::spawn(child.stdout.take().expect("piped stdout"));
        let err_collector = PipeCollector::spawn(child.stderr.take().expect("piped stderr"));
        let deadline = Instant::now() + timeout;
        let status = loop {
            if writer.as_ref().is_some_and(|w| w.is_finished()) {
                if let Some(Ok(Err(e))) = writer.take().map(|w| w.join()) {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(format!("command stdin write failed: {e}"));
                }
            }
            match child.try_wait().map_err(|e| e.to_string())? {
                Some(status) => break status,
                None if Instant::now() >= deadline => {
                    let _ = child.kill();
                    let _ = child.wait();
                    drop(writer.take());
                    return Err(format!("command timed out after {} s", timeout.as_secs()));
                }
                None => std::thread::sleep(Duration::from_millis(15)),
            }
        };
        if let Some(Ok(Err(e))) = writer.take().map(|w| w.join()) {
            return Err(format!("command stdin write failed: {e}"));
        }
        let (stdout, stderr_bytes) = drain_pipes(out_collector, err_collector, PIPE_DRAIN_GRACE);
        Ok(CommandOutput { ok: status.success(), stdout, stderr: String::from_utf8_lossy(&stderr_bytes).into_owned() })
    }
}

/// Finds `adb` from `MISTEL_ADB`, `ANDROID_HOME`/`ANDROID_SDK_ROOT`, `PATH`, and standard SDK folders.
pub fn find_adb() -> Option<PathBuf> {
    find_adb_with(&|k| std::env::var(k).ok(), &|p| p.is_file())
}

fn find_adb_with(env: &dyn Fn(&str) -> Option<String>, is_file: &dyn Fn(&Path) -> bool) -> Option<PathBuf> {
    let exe = if cfg!(windows) { "adb.exe" } else { "adb" };
    let mut candidates = Vec::new();
    if let Some(p) = env("MISTEL_ADB") {
        candidates.push(PathBuf::from(p));
    }
    for key in ["ANDROID_HOME", "ANDROID_SDK_ROOT"] {
        if let Some(p) = env(key) {
            candidates.push(Path::new(&p).join("platform-tools").join(exe));
        }
    }
    if let Some(path) = env("PATH") {
        candidates.extend(std::env::split_paths(&path).map(|d| d.join(exe)));
    }
    if cfg!(windows) {
        if let Some(local) = env("LOCALAPPDATA") {
            candidates.push(Path::new(&local).join("Android").join("Sdk").join("platform-tools").join(exe));
        }
    } else if let Some(home) = env("HOME") {
        candidates.push(Path::new(&home).join("Android").join("Sdk").join("platform-tools").join(exe));
    }
    candidates.into_iter().find(|p| is_file(p))
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct AdbListedDevice {
    serial: String,
    state: String,
    ready: bool,
    model: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct AdbPackage {
    package: String,
    version: Option<String>,
    debuggable: bool,
}

#[derive(Debug, Default)]
struct AdbAbout {
    maker: Option<String>,
    model: Option<String>,
    android: Option<String>,
    packages: Vec<AdbPackage>,
}

fn parse_adb_devices(text: &str) -> Vec<AdbListedDevice> {
    let keys = ["usb", "product", "model", "device", "transport_id"];
    let mut out = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with("List of devices") || line.starts_with('*') {
            continue;
        }
        let mut tokens = line.split_whitespace();
        let Some(serial) = tokens.next() else {
            continue;
        };
        let rest: Vec<&str> = tokens.collect();
        let state_words: Vec<&str> = rest
            .iter()
            .take_while(|t| !t.split_once(':').is_some_and(|(k, v)| keys.contains(&k) && !v.is_empty()))
            .copied()
            .collect();
        let state = state_words.join(" ");
        let ready = state_words.first().copied() == Some("device");
        let model = rest.iter().filter_map(|t| t.strip_prefix("model:")).next().map(|m| m.replace('_', " "));
        out.push(AdbListedDevice { serial: serial.to_string(), state, ready, model });
    }
    out
}

fn parse_adb_about(text: &str) -> AdbAbout {
    let mut about = AdbAbout::default();
    let mut current: Option<AdbPackage> = None;
    let non_empty = |s: &str| {
        let t = s.trim();
        (!t.is_empty()).then(|| t.to_string())
    };
    for line in text.lines() {
        let line = line.trim();
        if let Some(pkg) = line.strip_prefix("pkg=") {
            if let Some(prev) = current.take() {
                about.packages.push(prev);
            }
            if !pkg.is_empty() {
                current = Some(AdbPackage { package: pkg.to_string(), version: None, debuggable: false });
            }
        } else if let Some(v) = line.strip_prefix("versionName=") {
            if let Some(c) = current.as_mut() {
                c.version = non_empty(v);
            }
        } else if let Some(flags) = line.strip_prefix("pkgFlags=") {
            if let Some(c) = current.as_mut() {
                c.debuggable =
                    flags.split(|ch: char| !ch.is_ascii_alphanumeric() && ch != '_').any(|w| w == "DEBUGGABLE");
            }
        } else if let Some(v) = line.strip_prefix("maker=") {
            about.maker = non_empty(v);
        } else if let Some(v) = line.strip_prefix("model=") {
            about.model = non_empty(v);
        } else if let Some(v) = line.strip_prefix("android=") {
            about.android = non_empty(v);
        }
    }
    if let Some(prev) = current {
        about.packages.push(prev);
    }
    about
}

fn android_package_label(package: &str) -> String {
    match package {
        ANDROID_TEST_BUILD => "Peanuts Native test build".to_string(),
        ANDROID_DEV_BUILD => "Peanuts Native developer build".to_string(),
        ANDROID_RELEASE_BUILD => "Peanuts Native release build".to_string(),
        _ => format!("Android package ({package})"),
    }
}

/// Validates a smoke aspect string such as `"16:9"`, `"20:9"`, or `"2.222"`.
pub fn validate_smoke_aspect(raw: &str) -> Result<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.len() > 16
        || !trimmed.bytes().all(|b| b.is_ascii_digit() || b == b'.' || b == b':')
    {
        return Err(Error::Value(format!("invalid smoke aspect ratio {raw:?}")));
    }
    let ratio = if let Some((w_str, h_str)) = trimmed.split_once(':') {
        if h_str.contains(':') {
            return Err(Error::Value(format!("invalid smoke aspect ratio {raw:?}")));
        }
        let w: f64 = w_str.parse().map_err(|_| Error::Value(format!("invalid smoke aspect ratio {raw:?}")))?;
        let h: f64 = h_str.parse().map_err(|_| Error::Value(format!("invalid smoke aspect ratio {raw:?}")))?;
        if !w.is_finite() || !h.is_finite() || w <= 0.0 || h <= 0.0 {
            return Err(Error::Value(format!("invalid smoke aspect ratio {raw:?}")));
        }
        w / h
    } else {
        trimmed.parse::<f64>().map_err(|_| Error::Value(format!("invalid smoke aspect ratio {raw:?}")))?
    };
    if !ratio.is_finite() || ratio <= 0.0 {
        return Err(Error::Value(format!("invalid smoke aspect ratio {raw:?}")));
    }
    Ok(trimmed.to_string())
}

fn aspect_filename_slug(aspect: &str) -> String {
    aspect
        .chars()
        .map(|c| {
            if c == ':' {
                'x'
            } else if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') {
                c
            } else {
                '_'
            }
        })
        .collect()
}

/// Extracts positive finite FPS samples from Peanuts / `nxnative` / `stats` log lines.
pub fn parse_fps_from_logs(log: &str) -> Vec<f64> {
    let mut samples = Vec::new();
    for line in log.lines() {
        let lower = line.to_ascii_lowercase();
        let parsed = if let Some(idx) = lower.find("fps") {
            let head = lower[..idx].trim_end();
            let start = head.rfind(|c: char| !(c.is_ascii_digit() || c == '.')).map_or(0, |p| p + 1);
            let token = &head[start..];
            if token.is_empty() {
                None
            } else {
                token.parse::<f64>().ok()
            }
        } else {
            None
        }
        .or_else(|| {
            for pat in ["fps=", "fps:"] {
                if let Some(idx) = lower.find(pat) {
                    let tail = lower[idx + pat.len()..].trim_start();
                    let end = tail.find(|c: char| !(c.is_ascii_digit() || c == '.')).unwrap_or(tail.len());
                    if end > 0 {
                        if let Ok(v) = tail[..end].parse::<f64>() {
                            return Some(v);
                        }
                    }
                }
            }
            None
        });
        if let Some(fps) = parsed {
            if fps.is_finite() && fps > 0.0 && fps <= 1000.0 {
                samples.push(fps);
            }
        }
    }
    samples
}

fn summarize_fps(samples: &[f64]) -> (Option<f64>, Option<f64>) {
    if samples.is_empty() {
        return (None, None);
    }
    let round2 = |v: f64| (v * 100.0).round() / 100.0;
    let avg = samples.iter().sum::<f64>() / samples.len() as f64;
    let mut sorted = samples.to_vec();
    sorted.sort_by(f64::total_cmp);
    let idx = ((sorted.len() as f64 * 0.01).floor() as usize).min(sorted.len() - 1);
    let p1 = sorted[idx];
    (Some(round2(avg)), Some(round2(p1)))
}

#[derive(Debug, Default)]
struct LogTelemetry {
    temp_c_avg: Option<f64>,
    temp_c_peak: Option<f64>,
    power_w_avg: Option<f64>,
    cpu_frame_ms: Option<f64>,
    gpu_frame_ms: Option<f64>,
    ram_peak_mb: Option<f64>,
    ram_drift_mb_per_min: Option<f64>,
    render_passes_avg: Option<f64>,
}

fn extract_kv_number(lower: &str, keys: &[&str]) -> Option<f64> {
    for key in keys {
        let mut search_from = 0usize;
        while let Some(rel) = lower[search_from..].find(key) {
            let start = search_from + rel;
            let boundary_ok = start == 0 || !lower[..start].ends_with(|c: char| c.is_ascii_alphanumeric() || c == '_');
            let rest = &lower[start + key.len()..];
            search_from = start + key.len();
            if !boundary_ok {
                continue;
            }
            let tail = rest.trim_start();
            let end =
                tail.find(|c: char| !(c.is_ascii_digit() || c == '.' || c == '-' || c == '+')).unwrap_or(tail.len());
            if end > 0 {
                if let Ok(v) = tail[..end].parse::<f64>() {
                    if v.is_finite() {
                        return Some(v);
                    }
                }
            }
        }
    }
    None
}

fn summarize_mean(samples: &[f64]) -> Option<f64> {
    if samples.is_empty() {
        return None;
    }
    let avg = samples.iter().sum::<f64>() / samples.len() as f64;
    Some((avg * 100.0).round() / 100.0)
}

fn parse_telemetry_from_logs(log: &str) -> LogTelemetry {
    let mut temp_samples = Vec::new();
    let mut temp_peaks = Vec::new();
    let mut power_samples = Vec::new();
    let mut cpu_samples = Vec::new();
    let mut gpu_samples = Vec::new();
    let mut ram_peaks = Vec::new();
    let mut ram_drifts = Vec::new();
    let mut render_pass_samples = Vec::new();

    for line in log.lines() {
        let lower = line.to_ascii_lowercase();
        if let Some(v) = extract_kv_number(&lower, &["temp_c_avg=", "temp_c=", "temp_c:"]) {
            temp_samples.push(v);
        }
        if let Some(v) = extract_kv_number(&lower, &["temp_c_peak=", "temp_peak="]) {
            temp_peaks.push(v);
        }
        if let Some(v) = extract_kv_number(&lower, &["power_w_avg=", "power_w=", "power_w:"]) {
            if v >= 0.0 {
                power_samples.push(v);
            }
        }
        if let Some(v) = extract_kv_number(&lower, &["cpu_frame_ms=", "cpu_ms="]) {
            if v >= 0.0 {
                cpu_samples.push(v);
            }
        }
        if let Some(v) = extract_kv_number(&lower, &["gpu_frame_ms=", "gpu_ms="]) {
            if v >= 0.0 {
                gpu_samples.push(v);
            }
        }
        if let Some(v) = extract_kv_number(&lower, &["ram_peak_mb=", "ram_mb="]) {
            if v >= 0.0 {
                ram_peaks.push(v);
            }
        }
        if let Some(v) = extract_kv_number(&lower, &["ram_drift_mb_per_min=", "ram_drift="]) {
            ram_drifts.push(v);
        }
        if let Some(v) = extract_kv_number(&lower, &["render_passes_avg=", "render_passes="]) {
            if v >= 0.0 {
                render_pass_samples.push(v);
            }
        }
    }

    let round2 = |v: f64| (v * 100.0).round() / 100.0;
    let max_temp_sample = temp_samples.iter().copied().fold(None::<f64>, |acc, v| Some(acc.map_or(v, |m| m.max(v))));
    let max_explicit_peak = temp_peaks.iter().copied().fold(None::<f64>, |acc, v| Some(acc.map_or(v, |m| m.max(v))));
    let temp_c_peak = match (max_explicit_peak, max_temp_sample) {
        (Some(a), Some(b)) => Some(round2(a.max(b))),
        (Some(a), None) => Some(round2(a)),
        (None, Some(b)) => Some(round2(b)),
        (None, None) => None,
    };

    LogTelemetry {
        temp_c_avg: summarize_mean(&temp_samples),
        temp_c_peak,
        power_w_avg: summarize_mean(&power_samples),
        cpu_frame_ms: summarize_mean(&cpu_samples),
        gpu_frame_ms: summarize_mean(&gpu_samples),
        ram_peak_mb: ram_peaks.into_iter().reduce(f64::max).map(round2),
        ram_drift_mb_per_min: summarize_mean(&ram_drifts),
        render_passes_avg: summarize_mean(&render_pass_samples),
    }
}

fn logcat_level(line: &str) -> Option<char> {
    let slash = line.find('/')?;
    let level = line[..slash].chars().last()?;
    let open = line[slash..].find('(')? + slash;
    if line[open..].contains("): ") && matches!(level, 'V' | 'D' | 'I' | 'W' | 'E' | 'F') {
        Some(level)
    } else {
        None
    }
}

/// Collects missing-shader notices and error/warning lines from runtime log output.
pub fn collect_error_and_shader_lines(log: &str) -> (Vec<String>, Vec<String>) {
    let mut missing_shaders = Vec::new();
    let mut error_lines = Vec::new();
    for raw in log.lines() {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        let lower = trimmed.to_ascii_lowercase();
        let is_missing_shader = lower.contains("missing shader")
            || lower.contains("shader not found")
            || lower.contains("unmatched shader")
            || lower.contains("shader miss")
            || lower.contains("unknown shader")
            || (lower.contains("shader") && (lower.contains("missing") || lower.contains("failed")));
        if is_missing_shader && !missing_shaders.iter().any(|s| s == trimmed) {
            missing_shaders.push(trimmed.to_string());
        }

        let level = logcat_level(trimmed);
        let is_error = matches!(level, Some('E' | 'F'))
            || trimmed.contains("[RED]")
            || lower.contains("fatal")
            || lower.contains("sigsegv")
            || lower.contains("sigabrt")
            || lower.contains("panic")
            || lower.contains("crash")
            || ((lower.contains("error:") || lower.contains(" error ")) && !lower.contains("0 error"));
        if is_error && !error_lines.iter().any(|s| s == trimmed) {
            error_lines.push(trimmed.to_string());
        }
    }
    (missing_shaders, error_lines)
}

fn smoke_log_excerpt(log: &str) -> Vec<String> {
    let mut lines: Vec<String> = log.lines().map(str::trim).filter(|l| !l.is_empty()).map(str::to_string).collect();
    if lines.len() > 40 {
        let drain_end = lines.len() - 40;
        lines.drain(..drain_end);
    }
    lines
}

fn build_smoke_env_text(env_before: Option<&str>, save_copy: &str, aspect: &str) -> String {
    let mut out = String::new();
    if let Some(before) = env_before {
        for line in before.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty()
                || trimmed.starts_with(&format!("{DM_SAVE_ENV}="))
                || trimmed.starts_with(&format!("{DM_VK_PICTURE_ASPECT_ENV}="))
            {
                continue;
            }
            out.push_str(trimmed);
            out.push('\n');
        }
    }
    out.push_str(&format!("{DM_SAVE_ENV}={save_copy}\n"));
    if aspect != "16:9" {
        out.push_str(&format!("{DM_VK_PICTURE_ASPECT_ENV}={aspect}\n"));
    }
    out
}

fn normalize_smoke_inputs(opts: &SmokeOptions) -> Result<(String, Vec<String>, u32, Vec<String>)> {
    let norm_title = validate_title_id(&opts.title_id)?;
    let mut warnings = Vec::new();
    let aspects = if opts.aspects.is_empty() {
        vec!["16:9".to_string()]
    } else {
        let mut out = Vec::with_capacity(opts.aspects.len());
        for raw in &opts.aspects {
            let a = validate_smoke_aspect(raw)?;
            if !out.contains(&a) {
                out.push(a);
            }
        }
        out
    };
    let duration_secs = if opts.seconds == 0 {
        DEFAULT_SMOKE_SECONDS
    } else if opts.seconds > MAX_SMOKE_SECONDS {
        warnings
            .push(format!("requested smoke duration {} s clamped to maximum {} s", opts.seconds, MAX_SMOKE_SECONDS));
        MAX_SMOKE_SECONDS
    } else {
        opts.seconds
    };
    Ok((norm_title, aspects, duration_secs, warnings))
}

fn next_smoke_token() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static SEQ: AtomicU64 = AtomicU64::new(1);
    format!("mistel-smoke-{}-{}", std::process::id(), SEQ.fetch_add(1, Ordering::Relaxed))
}

fn planned_smoke_runs(
    aspects: Vec<String>,
    duration_secs: u32,
    norm_title: &str,
    out_dir: Option<&PathBuf>,
) -> Vec<SmokeAspectRun> {
    aspects
        .into_iter()
        .map(|aspect| {
            let screenshot_path =
                out_dir.map(|d| d.join(format!("smoke-{norm_title}-{}.png", aspect_filename_slug(&aspect))));
            SmokeAspectRun {
                aspect,
                started: false,
                stopped: false,
                duration_secs,
                fps_samples: Vec::new(),
                fps_avg: None,
                fps_p1: None,
                temp_c_avg: None,
                temp_c_peak: None,
                power_w_avg: None,
                cpu_frame_ms: None,
                gpu_frame_ms: None,
                ram_peak_mb: None,
                ram_drift_mb_per_min: None,
                render_passes_avg: None,
                missing_shaders: Vec::new(),
                error_lines: Vec::new(),
                screenshot_path,
                log_path: None,
                log_excerpt: Vec::new(),
            }
        })
        .collect()
}

/// Android ADB lab backend enforcing the strict test/dev package allowlist and `DM_SAVE` isolation.
pub struct AndroidAdbBackend {
    adb_path: Option<PathBuf>,
    runner: Arc<dyn CommandRunner>,
    step_sleep: Arc<dyn Fn(Duration) + Send + Sync>,
}

impl AndroidAdbBackend {
    pub fn system() -> Self {
        Self { adb_path: find_adb(), runner: Arc::new(SystemCommandRunner), step_sleep: Arc::new(std::thread::sleep) }
    }

    /// Creates an ADB backend pinned to an explicit `adb` path when provided, falling back to `find_adb()`.
    pub fn with_adb_path(adb_path: Option<PathBuf>) -> Self {
        Self {
            adb_path: adb_path.or_else(find_adb),
            runner: Arc::new(SystemCommandRunner),
            step_sleep: Arc::new(std::thread::sleep),
        }
    }

    pub fn with_runner(adb_path: Option<PathBuf>, runner: Arc<dyn CommandRunner>) -> Self {
        Self { adb_path, runner, step_sleep: Arc::new(std::thread::sleep) }
    }

    pub fn with_no_sleep(mut self) -> Self {
        self.step_sleep = Arc::new(|_| {});
        self
    }

    pub fn with_sleeper(mut self, step_sleep: Arc<dyn Fn(Duration) + Send + Sync>) -> Self {
        self.step_sleep = step_sleep;
        self
    }

    fn resolve_usable_target(&self, target_id: &str) -> Option<Result<(String, String, SaveIsolation)>> {
        let requested_pkg = if let Some(rest) = target_id.strip_prefix("android-adb:") {
            if let Some((_, pkg)) = rest.split_once(':') {
                pkg
            } else {
                rest
            }
        } else if target_id.starts_with("dev.nxnative.") || target_id.contains('.') {
            target_id
        } else {
            return None;
        };

        if let Err(e) = check_android_package(requested_pkg) {
            return Some(Err(e));
        }

        let (targets, diags) = self.discover();
        let matched = if target_id.starts_with("android-adb:") {
            targets.into_iter().find(|t| t.id == target_id)
        } else {
            targets.into_iter().find(|t| t.target == requested_pkg && t.usable)
        };

        match matched {
            Some(found) if found.usable => {
                let serial = found.serial.unwrap_or_default();
                if serial.is_empty() {
                    return Some(Err(Error::Value(format!("target {} has no device serial", found.id))));
                }
                Some(Ok((serial, found.target, found.save_isolation)))
            }
            Some(found) => {
                Some(Err(Error::Value(found.reason.unwrap_or_else(|| format!("target {} is not usable", found.id)))))
            }
            None => {
                let detail = diags.join("; ");
                Some(Err(Error::Value(if detail.is_empty() {
                    format!("android target {target_id} was not found on attached devices")
                } else {
                    format!("android target {target_id} is not available ({detail})")
                })))
            }
        }
    }
}

struct RemoteStageGuard<'a> {
    runner: &'a dyn CommandRunner,
    adb: &'a Path,
    serial: &'a str,
    stage_path: String,
}

impl Drop for RemoteStageGuard<'_> {
    fn drop(&mut self) {
        let cmd = format!("rm -f {}", self.stage_path);
        let _ = self.runner.run(self.adb, &["-s", self.serial, "exec-out", &cmd], None, ADB_TIMEOUT);
    }
}

fn parse_seed_discovery_line(line: &str) -> Option<(Option<String>, String)> {
    let trimmed = line.trim();
    if trimmed.is_empty() || trimmed == "@@none" {
        return None;
    }
    let parts: Vec<&str> = trimmed.splitn(2, char::is_whitespace).collect();
    if parts.len() == 2 && parts[0].len() == 64 && parts[0].bytes().all(|b| b.is_ascii_hexdigit()) {
        let path = parts[1].trim();
        let name = path.rsplit('/').next().unwrap_or(path).to_string();
        if is_seed_file_name(&name) {
            return Some((Some(parts[0].to_ascii_lowercase()), name));
        }
        return None;
    }
    let name = trimmed.rsplit('/').next().unwrap_or(trimmed).to_string();
    if is_seed_file_name(&name) {
        Some((None, name))
    } else {
        None
    }
}

impl LabBackend for AndroidAdbBackend {
    fn kind(&self) -> TargetKind {
        TargetKind::AndroidAdb
    }

    fn name(&self) -> &'static str {
        "android-adb"
    }

    fn discover(&self) -> (Vec<LabTarget>, Vec<String>) {
        let Some(adb) = &self.adb_path else {
            return (Vec::new(), vec!["android-adb: adb executable not found; skipping device discovery".to_string()]);
        };
        let out = match self.runner.run(adb, &["devices", "-l"], None, ADB_TIMEOUT) {
            Ok(o) if o.ok => o,
            Ok(o) => {
                let msg = o.stderr.trim();
                let why = if msg.is_empty() { "adb devices failed".to_string() } else { msg.to_string() };
                return (Vec::new(), vec![format!("android-adb: {why}")]);
            }
            Err(e) => return (Vec::new(), vec![format!("android-adb: {e}")]),
        };
        let devices = parse_adb_devices(&out.text());
        if devices.is_empty() {
            return (Vec::new(), vec!["android-adb: no Android devices attached".to_string()]);
        }

        let mut targets = Vec::new();
        let mut diagnostics = Vec::new();
        for dev in devices {
            if !dev.ready {
                let mut meta = BTreeMap::new();
                meta.insert("deviceState".to_string(), dev.state.clone());
                if let Some(m) = &dev.model {
                    meta.insert("model".to_string(), m.clone());
                }
                targets.push(LabTarget {
                    id: format!("android-adb:{}", dev.serial),
                    kind: TargetKind::AndroidAdb,
                    label: dev.model.unwrap_or_else(|| dev.serial.clone()),
                    target: String::new(),
                    serial: Some(dev.serial),
                    arch: "aarch64".to_string(),
                    usable: false,
                    reason: Some(format!("device is {}", dev.state)),
                    save_isolation: SaveIsolation::android_dm_save(),
                    metadata: meta,
                });
                continue;
            }

            let about = match self.runner.run(adb, &["-s", &dev.serial, "exec-out", ABOUT_CMD], None, ADB_TIMEOUT) {
                Ok(o) if o.ok => parse_adb_about(&o.text()),
                Ok(o) => {
                    diagnostics.push(format!("android-adb: {} query failed: {}", dev.serial, o.stderr.trim()));
                    continue;
                }
                Err(e) => {
                    diagnostics.push(format!("android-adb: {} query error: {e}", dev.serial));
                    continue;
                }
            };

            if about.packages.is_empty() {
                diagnostics.push(format!("android-adb: {} has no Peanuts Native package installed", dev.serial));
                continue;
            }

            for pkg in about.packages {
                let mut meta = BTreeMap::new();
                if let Some(maker) = &about.maker {
                    meta.insert("maker".to_string(), maker.clone());
                }
                if let Some(model) = about.model.as_ref().or(dev.model.as_ref()) {
                    meta.insert("model".to_string(), model.clone());
                }
                if let Some(android) = &about.android {
                    meta.insert("android".to_string(), android.clone());
                }
                if let Some(ver) = &pkg.version {
                    meta.insert("version".to_string(), ver.clone());
                }
                meta.insert("debuggable".to_string(), pkg.debuggable.to_string());

                let (usable, reason) = match check_android_package(&pkg.package) {
                    Err(e) => (false, Some(e.to_string())),
                    Ok(()) if !pkg.debuggable => {
                        (false, Some(format!("{} is installed without DEBUGGABLE flag", pkg.package)))
                    }
                    Ok(()) => (true, None),
                };

                targets.push(LabTarget {
                    id: format!("android-adb:{}:{}", dev.serial, pkg.package),
                    kind: TargetKind::AndroidAdb,
                    label: android_package_label(&pkg.package),
                    target: pkg.package,
                    serial: Some(dev.serial.clone()),
                    arch: "aarch64".to_string(),
                    usable,
                    reason,
                    save_isolation: SaveIsolation::android_dm_save(),
                    metadata: meta,
                });
            }
        }
        (targets, diagnostics)
    }

    fn validate_push_target(&self, target_id: &str) -> Option<Result<TargetValidation>> {
        if let Some(rest) = target_id.strip_prefix("android-adb:") {
            let Some((serial, package)) = rest.split_once(':') else {
                return Some(check_android_package(rest).map(|()| TargetValidation {
                    target_id: target_id.to_string(),
                    kind: TargetKind::AndroidAdb,
                    allowed: true,
                    save_isolation: SaveIsolation::android_dm_save(),
                    note: "package allowlisted with DM_SAVE isolation".to_string(),
                    checked_on_device: false,
                }));
            };
            if let Err(e) = check_android_package(package) {
                return Some(Err(e));
            }
            let (targets, diags) = self.discover();
            if let Some(found) = targets.iter().find(|t| t.id == target_id) {
                if found.usable {
                    return Some(Ok(TargetValidation {
                        target_id: found.id.clone(),
                        kind: TargetKind::AndroidAdb,
                        allowed: true,
                        save_isolation: found.save_isolation.clone(),
                        note: format!("verified debuggable test package on device {serial} with DM_SAVE isolation"),
                        checked_on_device: true,
                    }));
                }
                return Some(Err(Error::Value(
                    found.reason.clone().unwrap_or_else(|| format!("target {target_id} is not usable")),
                )));
            }
            let detail = diags.join("; ");
            return Some(Err(Error::Value(if detail.is_empty() {
                format!("android target {target_id} was not found on attached devices")
            } else {
                format!("android target {target_id} is not available ({detail})")
            })));
        }
        if target_id.starts_with("dev.nxnative.") || target_id.contains('.') {
            return Some(check_android_package(target_id).map(|()| TargetValidation {
                target_id: target_id.to_string(),
                kind: TargetKind::AndroidAdb,
                allowed: true,
                save_isolation: SaveIsolation::android_dm_save(),
                note: "package allowlisted with DM_SAVE isolation".to_string(),
                checked_on_device: false,
            }));
        }
        None
    }

    fn push_artifact(
        &self,
        target_id: &str,
        artifact_path: &Path,
        verify: &UniversalVerifyReport,
        bytes: &[u8],
        dry_run: bool,
    ) -> Option<Result<LabPushReport>> {
        let (serial, package, save_isolation) = match self.resolve_usable_target(target_id)? {
            Ok(v) => v,
            Err(e) => return Some(Err(e)),
        };
        let Some(adb) = &self.adb_path else {
            return Some(Err(Error::coded("lab.adb_missing", "adb executable not found")));
        };
        let Some(filename) = artifact_path.file_name().and_then(|s| s.to_str()) else {
            return Some(Err(Error::Value(format!("artifact path {} has no filename", artifact_path.display()))));
        };
        if let Err(e) = plain_device_name(filename) {
            return Some(Err(e));
        }

        let sha256 = sha256_hex(bytes);
        let sha12 = sha256[..12].to_string();
        let dest_rel = format!("files/incoming/{filename}");
        let canonical_target = format!("android-adb:{serial}:{package}");

        if dry_run {
            return Some(Ok(LabPushReport {
                ok: true,
                target_id: canonical_target,
                kind: TargetKind::AndroidAdb,
                artifact_path: artifact_path.display().to_string(),
                artifact_kind: verify.artifact_kind.clone(),
                sha256,
                bytes: bytes.len(),
                destination: format!("run-as:{package}:{dest_rel}"),
                dry_run: true,
                pushed: false,
                save_isolation,
                note: format!(
                    "dry-run: planned staging via /data/local/tmp/mistel-stage-{sha12} into {package}:{dest_rel}"
                ),
            }));
        }

        let stage_path = format!("/data/local/tmp/mistel-stage-{sha12}");
        let _guard =
            RemoteStageGuard { runner: self.runner.as_ref(), adb, serial: &serial, stage_path: stage_path.clone() };

        // 1. Stage via `adb exec-in` (avoids Windows `adb shell` stdin truncation).
        let exec_in_cmd = format!("cat > {stage_path}");
        match self.runner.run(adb, &["-s", &serial, "exec-in", &exec_in_cmd], Some(bytes), ADB_TRANSFER_TIMEOUT) {
            Ok(o) if o.ok => {}
            Ok(o) => {
                return Some(Err(Error::Value(format!("adb exec-in failed: {}", o.stderr.trim()))));
            }
            Err(e) => return Some(Err(Error::Value(format!("adb exec-in error: {e}")))),
        }

        // 2. Verify SHA-256 on device before copying into app storage.
        let sum_cmd = format!("sha256sum {stage_path}");
        let sum_out = match self.runner.run(adb, &["-s", &serial, "exec-out", &sum_cmd], None, ADB_TIMEOUT) {
            Ok(o) if o.ok => o,
            Ok(o) => {
                return Some(Err(Error::Value(format!("device sha256sum failed: {}", o.stderr.trim()))));
            }
            Err(e) => return Some(Err(Error::Value(format!("device sha256sum error: {e}")))),
        };
        let remote_sum = sum_out.text();
        if remote_sum.split_whitespace().next() != Some(sha256.as_str()) {
            return Some(Err(Error::Value(format!("staged artifact SHA-256 mismatch on device (expected {sha256})"))));
        }

        // 3. Copy atomically into the debuggable app's private incoming folder via `run-as`.
        let script = format!(
            "mkdir -p files/incoming && cp {stage_path} {dest_rel}.mistel && mv {dest_rel}.mistel {dest_rel} && echo @@written"
        );
        let run_as_line = format!("run-as {package} sh -c {}", shell_quote(&script));
        let copy_out =
            match self.runner.run(adb, &["-s", &serial, "exec-out", &run_as_line], None, ADB_TRANSFER_TIMEOUT) {
                Ok(o) => o,
                Err(e) => return Some(Err(Error::Value(format!("run-as copy failed: {e}")))),
            };
        let copy_text = copy_out.text();
        if !copy_out.ok || copy_text.contains("run-as:") || !copy_text.contains("@@written") {
            let detail = if copy_out.stderr.trim().is_empty() {
                copy_text.trim().to_string()
            } else {
                copy_out.stderr.trim().to_string()
            };
            return Some(Err(Error::Value(format!("run-as copy into {package} failed: {detail}"))));
        }

        Some(Ok(LabPushReport {
            ok: true,
            target_id: canonical_target,
            kind: TargetKind::AndroidAdb,
            artifact_path: artifact_path.display().to_string(),
            artifact_kind: verify.artifact_kind.clone(),
            sha256,
            bytes: bytes.len(),
            destination: format!("run-as:{package}:{dest_rel}"),
            dry_run: false,
            pushed: true,
            save_isolation,
            note: "staged via adb exec-in, verified with sha256sum, and copied into app sandbox via run-as".to_string(),
        }))
    }

    fn pull_seeds(
        &self,
        target_id: &str,
        title_id: &str,
        out_dir: &Path,
        dry_run: bool,
    ) -> Option<Result<LabPullReport>> {
        let (serial, package, _) = match self.resolve_usable_target(target_id)? {
            Ok(v) => v,
            Err(e) => return Some(Err(e)),
        };
        let Some(adb) = &self.adb_path else {
            return Some(Err(Error::coded("lab.adb_missing", "adb executable not found")));
        };
        let canonical_target = format!("android-adb:{serial}:{package}");
        let remote_dir = format!("files/seeds/{title_id}");

        let list_script = format!(
            "[ -d {remote_dir} ] || {{ echo @@none; exit 0; }}; \
             ls -1 {remote_dir} | while IFS= read -r f; do \
               case \"$f\" in *.seed|*.keys) [ -f \"{remote_dir}/$f\" ] && sha256sum \"{remote_dir}/$f\";; esac; \
             done"
        );
        let list_line = format!("run-as {package} sh -c {}", shell_quote(&list_script));
        let list_out = match self.runner.run(adb, &["-s", &serial, "exec-out", &list_line], None, ADB_TIMEOUT) {
            Ok(o) => o,
            Err(e) => return Some(Err(Error::Value(format!("failed to list seeds on {package}: {e}")))),
        };
        let list_text = list_out.text();
        if !list_out.ok || list_text.contains("run-as:") {
            return Some(Err(Error::Value(format!(
                "cannot list seeds in {package}: {}",
                if list_out.stderr.trim().is_empty() { list_text.trim() } else { list_out.stderr.trim() }
            ))));
        }

        let mut discovered: Vec<(Option<String>, String)> =
            list_text.lines().filter_map(parse_seed_discovery_line).collect();
        discovered.sort_by(|a, b| a.1.cmp(&b.1));
        discovered.dedup_by(|a, b| a.1 == b.1);

        let mut files = Vec::new();
        let mut pulled_count = 0usize;
        let mut skipped_count = 0usize;

        for (expected_sha, name) in discovered {
            let remote_path = format!("{remote_dir}/{name}");
            let local_path = out_dir.join(&name);

            if let Some(ref exp) = expected_sha {
                if local_path.is_file() {
                    if let Ok(existing) = read(&local_path) {
                        if sha256_hex(&existing) == *exp {
                            files.push(PulledSeedFile {
                                name,
                                remote_path,
                                local_path: local_path.display().to_string(),
                                sha256: exp.clone(),
                                bytes: existing.len(),
                                status: "skipped_unchanged".to_string(),
                            });
                            skipped_count += 1;
                            continue;
                        }
                    }
                }
            }

            if dry_run {
                files.push(PulledSeedFile {
                    name,
                    remote_path,
                    local_path: local_path.display().to_string(),
                    sha256: expected_sha.unwrap_or_default(),
                    bytes: 0,
                    status: "planned".to_string(),
                });
                continue;
            }

            let pull_cmd = format!("run-as {package} cat {remote_path}");
            let pull_out =
                match self.runner.run(adb, &["-s", &serial, "exec-out", &pull_cmd], None, ADB_TRANSFER_TIMEOUT) {
                    Ok(o) => o,
                    Err(e) => return Some(Err(Error::Value(format!("failed to pull {remote_path}: {e}")))),
                };
            if !pull_out.ok || pull_out.stdout.starts_with(b"run-as:") {
                return Some(Err(Error::Value(format!("failed to pull {remote_path}: {}", pull_out.stderr.trim()))));
            }
            let actual_sha = sha256_hex(&pull_out.stdout);

            let verified_sha = match expected_sha {
                Some(exp) => {
                    if actual_sha != exp {
                        return Some(Err(Error::Value(format!(
                            "SHA-256 mismatch pulling {remote_path}: expected {exp}, got {actual_sha}"
                        ))));
                    }
                    exp
                }
                None => {
                    let sum_cmd = format!("run-as {package} sha256sum {remote_path}");
                    let sum_out = match self.runner.run(adb, &["-s", &serial, "exec-out", &sum_cmd], None, ADB_TIMEOUT)
                    {
                        Ok(o) if o.ok => o,
                        Ok(o) => {
                            return Some(Err(Error::Value(format!(
                                "failed to verify {remote_path} sha256sum: {}",
                                o.stderr.trim()
                            ))));
                        }
                        Err(e) => {
                            return Some(Err(Error::Value(format!("failed to verify {remote_path} sha256sum: {e}"))));
                        }
                    };
                    let sum_text = sum_out.text();
                    let remote_sha = sum_text.split_whitespace().next().unwrap_or("");
                    if !remote_sha.eq_ignore_ascii_case(&actual_sha) {
                        return Some(Err(Error::Value(format!(
                            "SHA-256 mismatch pulling {remote_path}: device reported {remote_sha:?}, pulled {actual_sha}"
                        ))));
                    }
                    actual_sha.clone()
                }
            };

            if local_path.is_file() {
                if let Ok(existing) = read(&local_path) {
                    if sha256_hex(&existing) == verified_sha {
                        files.push(PulledSeedFile {
                            name,
                            remote_path,
                            local_path: local_path.display().to_string(),
                            sha256: verified_sha,
                            bytes: existing.len(),
                            status: "skipped_unchanged".to_string(),
                        });
                        skipped_count += 1;
                        continue;
                    }
                }
            }

            if let Err(e) = std::fs::create_dir_all(out_dir).map_err(|e| io_error(out_dir, &e)) {
                return Some(Err(e));
            }
            if let Err(e) = write_atomic(&local_path, &pull_out.stdout) {
                return Some(Err(e));
            }
            pulled_count += 1;
            files.push(PulledSeedFile {
                name,
                remote_path,
                local_path: local_path.display().to_string(),
                sha256: verified_sha,
                bytes: pull_out.stdout.len(),
                status: "pulled".to_string(),
            });
        }

        let note = if files.is_empty() {
            format!("no .seed or .keys files found under {remote_dir}")
        } else if dry_run {
            format!("dry-run: inspected {} seed files under {remote_dir}", files.len())
        } else {
            format!("pulled {pulled_count} file(s), skipped {skipped_count} unchanged")
        };

        Some(Ok(LabPullReport {
            ok: true,
            target_id: canonical_target,
            kind: TargetKind::AndroidAdb,
            title_id: title_id.to_string(),
            out_dir: out_dir.display().to_string(),
            dry_run,
            files,
            pulled_count,
            skipped_count,
            note,
        }))
    }

    fn pull_logs(
        &self,
        target_id: &str,
        title_id: Option<&str>,
        out_dir: &Path,
        lines: u32,
        dry_run: bool,
    ) -> Option<Result<LabLogsReport>> {
        let (serial, package, _) = match self.resolve_usable_target(target_id)? {
            Ok(v) => v,
            Err(e) => return Some(Err(e)),
        };
        let Some(adb) = &self.adb_path else {
            return Some(Err(Error::coded("lab.adb_missing", "adb executable not found")));
        };
        let canonical_target = format!("android-adb:{serial}:{package}");
        let clamped_lines = if lines == 0 { 2000 } else { lines.clamp(1, 50_000) };
        let line_str = clamped_lines.to_string();

        let logcat_cmd = format!(
            "{} -s {} logcat -d -v time -t {} -s nxnative:I peanuts-ctl:I AndroidRuntime:E DEBUG:I",
            adb.display(),
            serial,
            line_str
        );
        let probe_script = "for p in files/peanuts.log files/logs/*.log; do [ -f \"$p\" ] && echo \"$p\"; done";
        let probe_cmd = format!("run-as {package} sh -c {}", shell_quote(probe_script));

        let mut planned_commands = vec![logcat_cmd, format!("{} -s {} exec-out {}", adb.display(), serial, probe_cmd)];
        let mut files = Vec::new();
        let mut warnings = Vec::new();
        let mut logcat_path: Option<String> = None;
        let mut game_log_path: Option<String> = None;

        if dry_run {
            let planned_logcat = out_dir.join("logcat.txt");
            logcat_path = Some(planned_logcat.display().to_string());
            files.push(PulledLogFile {
                name: "logcat.txt".to_string(),
                source: "adb logcat".to_string(),
                local_path: planned_logcat.display().to_string(),
                sha256: String::new(),
                bytes: 0,
                status: "planned".to_string(),
            });
            return Some(Ok(LabLogsReport {
                ok: true,
                target_id: canonical_target,
                kind: TargetKind::AndroidAdb,
                title_id: title_id.map(str::to_string),
                out_dir: out_dir.display().to_string(),
                dry_run: true,
                logcat_path,
                game_log_path,
                files,
                planned_commands,
                warnings,
            }));
        }

        if let Err(e) = std::fs::create_dir_all(out_dir).map_err(|e| io_error(out_dir, &e)) {
            return Some(Err(e));
        }

        match self.runner.run(
            adb,
            &[
                "-s",
                &serial,
                "logcat",
                "-d",
                "-v",
                "time",
                "-t",
                &line_str,
                "-s",
                "nxnative:I",
                "peanuts-ctl:I",
                "AndroidRuntime:E",
                "DEBUG:I",
            ],
            None,
            ADB_TRANSFER_TIMEOUT,
        ) {
            Ok(o) if o.ok => {
                let local_logcat = out_dir.join("logcat.txt");
                if let Err(e) = write_atomic(&local_logcat, &o.stdout) {
                    return Some(Err(e));
                }
                let path_str = local_logcat.display().to_string();
                logcat_path = Some(path_str.clone());
                files.push(PulledLogFile {
                    name: "logcat.txt".to_string(),
                    source: "adb logcat".to_string(),
                    local_path: path_str,
                    sha256: sha256_hex(&o.stdout),
                    bytes: o.stdout.len(),
                    status: "pulled".to_string(),
                });
            }
            Ok(o) => warnings.push(format!("logcat read failed: {}", o.stderr.trim())),
            Err(e) => warnings.push(format!("logcat error: {e}")),
        }

        if let Ok(probe_out) = self.runner.run(adb, &["-s", &serial, "exec-out", &probe_cmd], None, ADB_TIMEOUT) {
            if probe_out.ok && !probe_out.text().contains("run-as:") {
                let mut candidates: Vec<String> = probe_out
                    .text()
                    .lines()
                    .map(str::trim)
                    .filter(|l| !l.is_empty() && (l.starts_with("files/peanuts.log") || l.starts_with("files/logs/")))
                    .map(str::to_string)
                    .collect();
                if let Some(tid) = title_id {
                    let lower_tid = tid.to_ascii_lowercase();
                    candidates.sort_by_key(|p| usize::from(!p.to_ascii_lowercase().contains(&lower_tid)));
                }
                for remote_rel in candidates {
                    if remote_rel.contains("..") {
                        continue;
                    }
                    let file_name = Path::new(&remote_rel)
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or("peanuts.log")
                        .to_string();
                    let read_app = format!("run-as {package} cat {}", shell_quote(&remote_rel));
                    planned_commands.push(format!("{} -s {} exec-out {}", adb.display(), serial, read_app));
                    match self.runner.run(adb, &["-s", &serial, "exec-out", &read_app], None, ADB_TRANSFER_TIMEOUT) {
                        Ok(o) if o.ok && !o.stdout.is_empty() => {
                            let local = out_dir.join(&file_name);
                            if let Err(e) = write_atomic(&local, &o.stdout) {
                                return Some(Err(e));
                            }
                            let path_str = local.display().to_string();
                            if game_log_path.is_none() {
                                game_log_path = Some(path_str.clone());
                            }
                            files.push(PulledLogFile {
                                name: file_name,
                                source: format!("{package}:{remote_rel}"),
                                local_path: path_str,
                                sha256: sha256_hex(&o.stdout),
                                bytes: o.stdout.len(),
                                status: "pulled".to_string(),
                            });
                        }
                        Ok(o) => warnings.push(format!("failed to pull {remote_rel}: {}", o.stderr.trim())),
                        Err(e) => warnings.push(format!("error pulling {remote_rel}: {e}")),
                    }
                }
            }
        }

        Some(Ok(LabLogsReport {
            ok: !files.is_empty(),
            target_id: canonical_target,
            kind: TargetKind::AndroidAdb,
            title_id: title_id.map(str::to_string),
            out_dir: out_dir.display().to_string(),
            dry_run: false,
            logcat_path,
            game_log_path,
            files,
            planned_commands,
            warnings,
        }))
    }

    fn run_smoke(&self, target_id: &str, opts: &SmokeOptions) -> Option<Result<SmokeReport>> {
        let (norm_title, aspects, duration_secs, mut warnings) = match normalize_smoke_inputs(opts) {
            Ok(v) => v,
            Err(e) => return Some(Err(e)),
        };
        let (serial, package, _) = match self.resolve_usable_target(target_id)? {
            Ok(v) => v,
            Err(e) => return Some(Err(e)),
        };
        let Some(adb) = &self.adb_path else {
            return Some(Err(Error::coded("lab.adb_missing", "adb executable not found")));
        };

        let canonical_target = format!("android-adb:{serial}:{package}");
        let files_dir = format!("/sdcard/Android/data/{package}/files");
        let env_path = format!("{files_dir}/env-{norm_title}.txt");
        let save_copy = format!("{files_dir}/saves-mistel/{norm_title}");

        let mut planned_commands = Vec::new();
        for aspect in &aspects {
            planned_commands.push(format!("write {env_path} ({DM_SAVE_ENV}={save_copy}, aspect={aspect})"));
            planned_commands.push(format!(
                "adb -s {serial} shell am start -n {package}/dev.peanuts.ctl.Command -e cmd play -e title_id {norm_title}"
            ));
            planned_commands.push(format!(
                "adb -s {serial} shell am start -n {package}/dev.peanuts.ctl.Command -e cmd game -e do ctl -e line stats"
            ));
            planned_commands.push(format!("adb -s {serial} logcat -d -v time -s nxnative:I peanuts-ctl:I"));
            if let Some(out_dir) = &opts.out_dir {
                let png = out_dir.join(format!("smoke-{norm_title}-{}.png", aspect_filename_slug(aspect)));
                planned_commands.push(format!("adb -s {serial} exec-out screencap -p > {}", png.display()));
            }
            planned_commands.push(format!(
                "adb -s {serial} shell am start -n {package}/dev.peanuts.ctl.Command -e cmd game -e do stop -e confirm true"
            ));
        }
        planned_commands.push(format!("restore {env_path}"));

        if opts.dry_run {
            let runs = planned_smoke_runs(aspects, duration_secs, &norm_title, opts.out_dir.as_ref());
            return Some(Ok(SmokeReport {
                ok: true,
                target_id: canonical_target,
                title_id: norm_title,
                dry_run: true,
                save_isolated: true,
                env_restored: true,
                runs,
                planned_commands,
                warnings,
            }));
        }

        let env_before = match read_android_env_file(self.runner.as_ref(), adb, &serial, &package, &env_path) {
            Ok(v) => v,
            Err(e) => return Some(Err(e)),
        };

        let copy_script = format!(
            "rm -rf {save_copy} && mkdir -p {save_copy} && \
             if [ -d {files_dir}/saves/{norm_title} ]; then cp -r {files_dir}/saves/{norm_title}/. {save_copy}/; fi && \
             echo @@copied"
        );
        let copy_line = format!("run-as {package} sh -c {}", shell_quote(&copy_script));
        let copy_out = match self.runner.run(adb, &["-s", &serial, "exec-out", &copy_line], None, ADB_TRANSFER_TIMEOUT)
        {
            Ok(o) => o,
            Err(e) => return Some(Err(Error::Value(format!("failed to prepare isolated save copy: {e}")))),
        };
        if !copy_out.ok || !copy_out.text().contains("@@copied") {
            return Some(Err(Error::Value(format!(
                "failed to prepare isolated save copy in {package}: {}",
                if copy_out.stderr.trim().is_empty() {
                    copy_out.text().trim().to_string()
                } else {
                    copy_out.stderr.trim().to_string()
                }
            ))));
        }

        let mut guard = AndroidEnvGuard {
            runner: self.runner.as_ref(),
            adb,
            serial: &serial,
            package: &package,
            env_path: env_path.clone(),
            env_before: env_before.clone(),
            game_started: false,
            restored: false,
        };

        let mut runs = Vec::with_capacity(aspects.len());
        for aspect in aspects {
            let env_text = build_smoke_env_text(env_before.as_deref(), &save_copy, &aspect);
            if let Err(e) =
                write_android_env_file(self.runner.as_ref(), adb, &serial, &package, &env_path, Some(&env_text))
            {
                return Some(Err(e));
            }

            let play_id = next_smoke_token();
            let play_cmd = format!(
                "am start -n {package}/dev.peanuts.ctl.Command -e cmd play -e title_id {norm_title} -e id {play_id}"
            );
            let play_out = match self.runner.run(adb, &["-s", &serial, "shell", &play_cmd], None, ADB_TIMEOUT) {
                Ok(o) => o,
                Err(e) => return Some(Err(Error::Value(format!("failed to start {norm_title}: {e}")))),
            };
            let play_text = play_out.text();
            if !play_out.ok || play_text.contains("Error:") || play_text.contains("SecurityException") {
                return Some(Err(Error::Value(format!(
                    "Peanuts did not start {norm_title}: {}",
                    if play_out.stderr.trim().is_empty() {
                        play_text.trim().to_string()
                    } else {
                        play_out.stderr.trim().to_string()
                    }
                ))));
            }
            guard.game_started = true;

            (self.step_sleep)(Duration::from_secs(u64::from(duration_secs)));

            let stats_id = next_smoke_token();
            let stats_cmd = format!(
                "am start -n {package}/dev.peanuts.ctl.Command -e cmd game -e do ctl -e line stats -e id {stats_id}"
            );
            let stats_out = match self.runner.run(adb, &["-s", &serial, "shell", &stats_cmd], None, ADB_TIMEOUT) {
                Ok(o) => o,
                Err(e) => return Some(Err(Error::Value(format!("failed to query ctl stats: {e}")))),
            };
            let stats_text = stats_out.text();
            if !stats_out.ok || stats_text.contains("Error:") || stats_text.contains("SecurityException") {
                return Some(Err(Error::Value(format!(
                    "Peanuts control stats failed: {}",
                    if stats_out.stderr.trim().is_empty() {
                        stats_text.trim().to_string()
                    } else {
                        stats_out.stderr.trim().to_string()
                    }
                ))));
            }

            (self.step_sleep)(Duration::from_millis(250));

            let log_out = match self.runner.run(
                adb,
                &["-s", &serial, "logcat", "-d", "-v", "time", "-s", "nxnative:I", "peanuts-ctl:I"],
                None,
                ADB_TIMEOUT,
            ) {
                Ok(o) if o.ok => o.text(),
                Ok(o) => {
                    warnings.push(format!("logcat read failed for aspect {aspect}: {}", o.stderr.trim()));
                    String::new()
                }
                Err(e) => {
                    warnings.push(format!("logcat read error for aspect {aspect}: {e}"));
                    String::new()
                }
            };

            let fps_samples = parse_fps_from_logs(&log_out);
            let (fps_avg, fps_p1) = summarize_fps(&fps_samples);
            let telemetry = parse_telemetry_from_logs(&log_out);
            let (missing_shaders, error_lines) = collect_error_and_shader_lines(&log_out);
            let log_excerpt = smoke_log_excerpt(&log_out);

            let mut screenshot_path = None;
            let mut log_path = None;
            if let Some(out_dir) = &opts.out_dir {
                if !log_out.trim().is_empty() {
                    if let Err(e) = std::fs::create_dir_all(out_dir).map_err(|e| io_error(out_dir, &e)) {
                        return Some(Err(e));
                    }
                    let log_file = out_dir.join(format!("smoke-{norm_title}-{}.log", aspect_filename_slug(&aspect)));
                    if let Err(e) = write_atomic(&log_file, log_out.as_bytes()) {
                        return Some(Err(e));
                    }
                    log_path = Some(log_file);
                }
                match self.runner.run(adb, &["-s", &serial, "exec-out", "screencap", "-p"], None, ADB_TRANSFER_TIMEOUT)
                {
                    Ok(o) if o.ok && !o.stdout.is_empty() => {
                        if let Err(e) = std::fs::create_dir_all(out_dir).map_err(|e| io_error(out_dir, &e)) {
                            return Some(Err(e));
                        }
                        let png = out_dir.join(format!("smoke-{norm_title}-{}.png", aspect_filename_slug(&aspect)));
                        if let Err(e) = write_atomic(&png, &o.stdout) {
                            return Some(Err(e));
                        }
                        screenshot_path = Some(png);
                    }
                    Ok(o) => warnings.push(format!("screencap skipped for aspect {aspect}: {}", o.stderr.trim())),
                    Err(e) => warnings.push(format!("screencap failed for aspect {aspect}: {e}")),
                }
            }

            let stop_id = next_smoke_token();
            let stop_cmd = format!(
                "am start -n {package}/dev.peanuts.ctl.Command -e cmd game -e do stop -e confirm true -e id {stop_id}"
            );
            let stop_out = match self.runner.run(adb, &["-s", &serial, "shell", &stop_cmd], None, ADB_TIMEOUT) {
                Ok(o) => o,
                Err(e) => return Some(Err(Error::Value(format!("failed to stop {norm_title}: {e}")))),
            };
            let stop_text = stop_out.text();
            if !stop_out.ok || stop_text.contains("Error:") || stop_text.contains("SecurityException") {
                return Some(Err(Error::Value(format!(
                    "Peanuts failed to stop {norm_title}: {}",
                    if stop_out.stderr.trim().is_empty() {
                        stop_text.trim().to_string()
                    } else {
                        stop_out.stderr.trim().to_string()
                    }
                ))));
            }
            guard.game_started = false;

            runs.push(SmokeAspectRun {
                aspect,
                started: true,
                stopped: true,
                duration_secs,
                fps_samples,
                fps_avg,
                fps_p1,
                temp_c_avg: telemetry.temp_c_avg,
                temp_c_peak: telemetry.temp_c_peak,
                power_w_avg: telemetry.power_w_avg,
                cpu_frame_ms: telemetry.cpu_frame_ms,
                gpu_frame_ms: telemetry.gpu_frame_ms,
                ram_peak_mb: telemetry.ram_peak_mb,
                ram_drift_mb_per_min: telemetry.ram_drift_mb_per_min,
                render_passes_avg: telemetry.render_passes_avg,
                missing_shaders,
                error_lines,
                screenshot_path,
                log_path,
                log_excerpt,
            });
        }

        if let Err(e) = guard.restore_now() {
            return Some(Err(e));
        }

        let ok = runs.iter().all(|r| r.started && r.stopped);
        Some(Ok(SmokeReport {
            ok,
            target_id: canonical_target,
            title_id: norm_title,
            dry_run: false,
            save_isolated: true,
            env_restored: true,
            runs,
            planned_commands,
            warnings,
        }))
    }
}

fn read_android_env_file(
    runner: &dyn CommandRunner,
    adb: &Path,
    serial: &str,
    package: &str,
    env_path: &str,
) -> Result<Option<String>> {
    let read_script = format!(
        "[ -f {env_path} ] && {{ echo @@there; cat {env_path} 2>/dev/null || echo @@unreadable; }} || echo @@absent"
    );
    let as_app = format!("run-as {package} sh -c {}", shell_quote(&read_script));
    let mut text = match runner.run(adb, &["-s", serial, "exec-out", &as_app], None, ADB_TIMEOUT) {
        Ok(o) if o.ok => o.text(),
        _ => String::new(),
    };
    if (!text.starts_with("@@there") && !text.starts_with("@@absent")) || text.contains("@@unreadable") {
        let plain = format!("sh -c {}", shell_quote(&read_script));
        text = runner
            .run(adb, &["-s", serial, "exec-out", &plain], None, ADB_TIMEOUT)
            .map_err(|e| Error::Value(format!("failed to read {env_path}: {e}")))?
            .text();
    }
    if text.contains("@@unreadable") {
        return Err(Error::Value(format!("{env_path} cannot be read; refusing to overwrite before saving backup")));
    }
    if let Some(body) = text.strip_prefix("@@there\n") {
        Ok(Some(body.to_string()))
    } else if text.starts_with("@@there") {
        Ok(Some(String::new()))
    } else {
        Ok(None)
    }
}

fn write_android_env_file(
    runner: &dyn CommandRunner,
    adb: &Path,
    serial: &str,
    package: &str,
    env_path: &str,
    content: Option<&str>,
) -> Result<()> {
    match content {
        Some(body) => {
            use std::sync::atomic::{AtomicU64, Ordering};
            static NEXT: AtomicU64 = AtomicU64::new(1);
            let n = NEXT.fetch_add(1, Ordering::Relaxed);
            let stage_path = format!("/data/local/tmp/mistel-env-{}-{n}", std::process::id());
            let _guard = RemoteStageGuard { runner, adb, serial, stage_path: stage_path.clone() };
            let sha = sha256_hex(body.as_bytes());

            let exec_in_cmd = format!("cat > {stage_path}");
            let in_out = runner
                .run(adb, &["-s", serial, "exec-in", &exec_in_cmd], Some(body.as_bytes()), ADB_TRANSFER_TIMEOUT)
                .map_err(|e| Error::Value(format!("adb exec-in failed for {env_path}: {e}")))?;
            if !in_out.ok {
                return Err(Error::Value(format!("adb exec-in failed for {env_path}: {}", in_out.stderr.trim())));
            }

            let sum_cmd = format!("sha256sum {stage_path}");
            let sum_out = runner
                .run(adb, &["-s", serial, "exec-out", &sum_cmd], None, ADB_TIMEOUT)
                .map_err(|e| Error::Value(format!("device sha256sum failed for {env_path}: {e}")))?;
            if !sum_out.ok || sum_out.text().split_whitespace().next() != Some(sha.as_str()) {
                return Err(Error::Value(format!("staged env SHA-256 mismatch for {env_path}")));
            }

            let write_script =
                format!("cp {stage_path} {env_path}.mistel && mv {env_path}.mistel {env_path} && echo @@ok");
            for as_app in [false, true] {
                let cmd = if as_app {
                    format!("run-as {package} sh -c {}", shell_quote(&write_script))
                } else {
                    format!("sh -c {}", shell_quote(&write_script))
                };
                if let Ok(o) = runner.run(adb, &["-s", serial, "exec-out", &cmd], None, ADB_TIMEOUT) {
                    if o.ok && o.text().contains("@@ok") {
                        return Ok(());
                    }
                }
            }
            Err(Error::Value(format!("failed to write {env_path}")))
        }
        None => {
            let rm_script = format!("rm -f {env_path} && [ ! -e {env_path} ] && echo @@ok");
            for as_app in [false, true] {
                let cmd = if as_app {
                    format!("run-as {package} sh -c {}", shell_quote(&rm_script))
                } else {
                    format!("sh -c {}", shell_quote(&rm_script))
                };
                if let Ok(o) = runner.run(adb, &["-s", serial, "exec-out", &cmd], None, ADB_TIMEOUT) {
                    if o.ok && o.text().contains("@@ok") {
                        return Ok(());
                    }
                }
            }
            Err(Error::Value(format!("failed to remove {env_path}")))
        }
    }
}

struct AndroidEnvGuard<'a> {
    runner: &'a dyn CommandRunner,
    adb: &'a Path,
    serial: &'a str,
    package: &'a str,
    env_path: String,
    env_before: Option<String>,
    game_started: bool,
    restored: bool,
}

impl AndroidEnvGuard<'_> {
    fn restore_now(&mut self) -> Result<()> {
        let res = write_android_env_file(
            self.runner,
            self.adb,
            self.serial,
            self.package,
            &self.env_path,
            self.env_before.as_deref(),
        );
        if res.is_ok() {
            self.restored = true;
        }
        res
    }
}

impl Drop for AndroidEnvGuard<'_> {
    fn drop(&mut self) {
        if self.game_started {
            let stop_id = next_smoke_token();
            let stop_cmd = format!(
                "am start -n {}/dev.peanuts.ctl.Command -e cmd game -e do stop -e confirm true -e id {}",
                self.package, stop_id
            );
            let _ = self.runner.run(self.adb, &["-s", self.serial, "shell", &stop_cmd], None, ADB_TIMEOUT);
            self.game_started = false;
        }
        if !self.restored {
            let _ = write_android_env_file(
                self.runner,
                self.adb,
                self.serial,
                self.package,
                &self.env_path,
                self.env_before.as_deref(),
            );
            self.restored = true;
        }
    }
}

/// Configuration for a local PC-native test runtime target.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DesktopTargetSpec {
    pub id: String,
    pub label: String,
    pub executable: PathBuf,
    pub save_sandbox_dir: PathBuf,
    #[serde(default = "default_host_arch")]
    pub arch: String,
    #[serde(default)]
    pub test_only: bool,
}

fn default_host_arch() -> String {
    std::env::consts::ARCH.to_string()
}

/// Local PC-native lab backend for future desktop runtimes and isolated save sandboxes.
pub struct DesktopLocalBackend {
    specs: Vec<DesktopTargetSpec>,
    diagnostics: Vec<String>,
    runner: Arc<dyn CommandRunner>,
}

impl Default for DesktopLocalBackend {
    fn default() -> Self {
        Self { specs: Vec::new(), diagnostics: Vec::new(), runner: Arc::new(SystemCommandRunner) }
    }
}

impl std::fmt::Debug for DesktopLocalBackend {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DesktopLocalBackend")
            .field("specs", &self.specs)
            .field("diagnostics", &self.diagnostics)
            .finish()
    }
}

impl DesktopLocalBackend {
    pub fn new(specs: Vec<DesktopTargetSpec>) -> Self {
        Self { specs, diagnostics: Vec::new(), runner: Arc::new(SystemCommandRunner) }
    }

    pub fn with_runner(specs: Vec<DesktopTargetSpec>, runner: Arc<dyn CommandRunner>) -> Self {
        Self { specs, diagnostics: Vec::new(), runner }
    }

    /// Loads desktop target descriptors from `MISTEL_DESKTOP_TARGETS` (JSON file or directory of JSON files).
    /// Returns an empty backend cleanly when the environment variable is unset.
    pub fn from_env() -> Self {
        let Ok(raw) = std::env::var("MISTEL_DESKTOP_TARGETS") else {
            return Self::default();
        };
        let path = PathBuf::from(raw.trim());
        if path.as_os_str().is_empty() || !path.exists() {
            return Self::default();
        }
        Self::from_path(&path)
    }

    pub fn from_path(path: &Path) -> Self {
        let mut specs = Vec::new();
        let mut diagnostics = Vec::new();
        if path.is_file() {
            match std::fs::read_to_string(path)
                .map_err(|e| e.to_string())
                .and_then(|s| serde_json::from_str::<Vec<DesktopTargetSpec>>(&s).map_err(|e| e.to_string()))
            {
                Ok(parsed) => specs.extend(parsed),
                Err(e) => diagnostics.push(format!("desktop-local: failed to load {}: {e}", path.display())),
            }
        } else if path.is_dir() {
            match std::fs::read_dir(path) {
                Ok(rd) => {
                    let mut entries: Vec<_> = rd.filter_map(|e| e.ok()).collect();
                    entries.sort_by_key(|e| e.file_name());
                    for entry in entries {
                        let p = entry.path();
                        if p.extension().and_then(|e| e.to_str()) != Some("json") {
                            continue;
                        }
                        match std::fs::read_to_string(&p)
                            .map_err(|e| e.to_string())
                            .and_then(|s| serde_json::from_str::<DesktopTargetSpec>(&s).map_err(|e| e.to_string()))
                        {
                            Ok(spec) => specs.push(spec),
                            Err(e) => diagnostics.push(format!("desktop-local: failed to load {}: {e}", p.display())),
                        }
                    }
                }
                Err(e) => diagnostics.push(format!("desktop-local: failed to read {}: {e}", path.display())),
            }
        }
        Self { specs, diagnostics, runner: Arc::new(SystemCommandRunner) }
    }

    fn validate_spec(&self, spec: &DesktopTargetSpec) -> std::result::Result<(), String> {
        if spec.id.trim().is_empty() {
            return Err("desktop target id cannot be empty".into());
        }
        if !spec.test_only {
            return Err(format!("desktop target {:?} is not marked test_only", spec.id));
        }
        if spec.save_sandbox_dir.as_os_str().is_empty() || spec.save_sandbox_dir.parent().is_none() {
            return Err(format!("desktop target {:?} lacks an isolated save sandbox directory", spec.id));
        }
        if !spec.executable.is_file() {
            return Err(format!("desktop executable not found: {}", spec.executable.display()));
        }
        Ok(())
    }

    fn target_id_for(spec: &DesktopTargetSpec) -> String {
        if spec.id.starts_with("desktop-local:") {
            spec.id.clone()
        } else {
            format!("desktop-local:{}", spec.id)
        }
    }
}

impl LabBackend for DesktopLocalBackend {
    fn kind(&self) -> TargetKind {
        TargetKind::DesktopLocal
    }

    fn name(&self) -> &'static str {
        "desktop-local"
    }

    fn discover(&self) -> (Vec<LabTarget>, Vec<String>) {
        let mut targets = Vec::new();
        for spec in &self.specs {
            let (usable, reason) = match self.validate_spec(spec) {
                Ok(()) => (true, None),
                Err(msg) => (false, Some(msg)),
            };
            let mut meta = BTreeMap::new();
            meta.insert("testOnly".to_string(), spec.test_only.to_string());
            meta.insert("saveSandbox".to_string(), spec.save_sandbox_dir.display().to_string());
            targets.push(LabTarget {
                id: Self::target_id_for(spec),
                kind: TargetKind::DesktopLocal,
                label: spec.label.clone(),
                target: spec.executable.display().to_string(),
                serial: None,
                arch: spec.arch.clone(),
                usable,
                reason,
                save_isolation: SaveIsolation::desktop_sandbox(&spec.save_sandbox_dir),
                metadata: meta,
            });
        }
        (targets, self.diagnostics.clone())
    }

    fn validate_push_target(&self, target_id: &str) -> Option<Result<TargetValidation>> {
        let matched = self.specs.iter().find(|s| Self::target_id_for(s) == target_id || s.id == target_id);
        if let Some(spec) = matched {
            return Some(match self.validate_spec(spec) {
                Ok(()) => Ok(TargetValidation {
                    target_id: Self::target_id_for(spec),
                    kind: TargetKind::DesktopLocal,
                    allowed: true,
                    save_isolation: SaveIsolation::desktop_sandbox(&spec.save_sandbox_dir),
                    note: "verified local test runtime with isolated DM_SAVE sandbox".to_string(),
                    checked_on_device: true,
                }),
                Err(msg) => Err(Error::Value(msg)),
            });
        }
        if target_id.starts_with("desktop-local:") {
            return Some(Err(Error::Value(format!("desktop target {target_id:?} is not configured"))));
        }
        None
    }

    fn push_artifact(
        &self,
        target_id: &str,
        artifact_path: &Path,
        verify: &UniversalVerifyReport,
        bytes: &[u8],
        dry_run: bool,
    ) -> Option<Result<LabPushReport>> {
        let matched = self.specs.iter().find(|s| Self::target_id_for(s) == target_id || s.id == target_id);
        let spec = match matched {
            Some(s) => s,
            None => {
                if target_id.starts_with("desktop-local:") {
                    return Some(Err(Error::Value(format!("desktop target {target_id:?} is not configured"))));
                }
                return None;
            }
        };
        if let Err(msg) = self.validate_spec(spec) {
            return Some(Err(Error::Value(msg)));
        }
        let Some(filename) = artifact_path.file_name().and_then(|s| s.to_str()) else {
            return Some(Err(Error::Value(format!("artifact path {} has no filename", artifact_path.display()))));
        };
        if let Err(e) = plain_device_name(filename) {
            return Some(Err(e));
        }

        let incoming_dir = spec.save_sandbox_dir.join("incoming");
        let dest = incoming_dir.join(filename);
        let sha256 = sha256_hex(bytes);
        let canonical_target = Self::target_id_for(spec);

        if !dry_run {
            if let Err(e) = std::fs::create_dir_all(&incoming_dir).map_err(|e| io_error(&incoming_dir, &e)) {
                return Some(Err(e));
            }
            if let Err(e) = write_atomic(&dest, bytes) {
                return Some(Err(e));
            }
        }

        Some(Ok(LabPushReport {
            ok: true,
            target_id: canonical_target,
            kind: TargetKind::DesktopLocal,
            artifact_path: artifact_path.display().to_string(),
            artifact_kind: verify.artifact_kind.clone(),
            sha256,
            bytes: bytes.len(),
            destination: dest.display().to_string(),
            dry_run,
            pushed: !dry_run,
            save_isolation: SaveIsolation::desktop_sandbox(&spec.save_sandbox_dir),
            note: if dry_run {
                "dry-run: planned atomic stage into desktop sandbox incoming directory".to_string()
            } else {
                "staged atomically into desktop sandbox incoming directory".to_string()
            },
        }))
    }

    fn pull_seeds(
        &self,
        target_id: &str,
        title_id: &str,
        out_dir: &Path,
        dry_run: bool,
    ) -> Option<Result<LabPullReport>> {
        let matched = self.specs.iter().find(|s| Self::target_id_for(s) == target_id || s.id == target_id);
        let spec = match matched {
            Some(s) => s,
            None => {
                if target_id.starts_with("desktop-local:") {
                    return Some(Err(Error::Value(format!("desktop target {target_id:?} is not configured"))));
                }
                return None;
            }
        };
        if let Err(msg) = self.validate_spec(spec) {
            return Some(Err(Error::Value(msg)));
        }
        let canonical_target = Self::target_id_for(spec);
        let seeds_dir = spec.save_sandbox_dir.join("seeds").join(title_id);
        if !seeds_dir.is_dir() {
            return Some(Ok(LabPullReport {
                ok: true,
                target_id: canonical_target,
                kind: TargetKind::DesktopLocal,
                title_id: title_id.to_string(),
                out_dir: out_dir.display().to_string(),
                dry_run,
                files: Vec::new(),
                pulled_count: 0,
                skipped_count: 0,
                note: format!("no seed directory found at {}", seeds_dir.display()),
            }));
        }

        let rd = match std::fs::read_dir(&seeds_dir) {
            Ok(rd) => rd,
            Err(e) => return Some(Err(io_error(&seeds_dir, &e))),
        };
        let mut names = Vec::new();
        for entry in rd.flatten() {
            let p = entry.path();
            if !p.is_file() {
                continue;
            }
            if let Some(name) = p.file_name().and_then(|s| s.to_str()) {
                if is_seed_file_name(name) {
                    names.push(name.to_string());
                }
            }
        }
        names.sort();

        let mut files = Vec::new();
        let mut pulled_count = 0usize;
        let mut skipped_count = 0usize;

        for name in names {
            let src_path = seeds_dir.join(&name);
            let local_path = out_dir.join(&name);
            let bytes = match read(&src_path) {
                Ok(b) => b,
                Err(e) => return Some(Err(e)),
            };
            let sha = sha256_hex(&bytes);

            if local_path.is_file() {
                if let Ok(existing) = read(&local_path) {
                    if sha256_hex(&existing) == sha {
                        files.push(PulledSeedFile {
                            name,
                            remote_path: src_path.display().to_string(),
                            local_path: local_path.display().to_string(),
                            sha256: sha,
                            bytes: existing.len(),
                            status: "skipped_unchanged".to_string(),
                        });
                        skipped_count += 1;
                        continue;
                    }
                }
            }

            if dry_run {
                files.push(PulledSeedFile {
                    name,
                    remote_path: src_path.display().to_string(),
                    local_path: local_path.display().to_string(),
                    sha256: sha,
                    bytes: bytes.len(),
                    status: "planned".to_string(),
                });
                continue;
            }

            if let Err(e) = std::fs::create_dir_all(out_dir).map_err(|e| io_error(out_dir, &e)) {
                return Some(Err(e));
            }
            if let Err(e) = write_atomic(&local_path, &bytes) {
                return Some(Err(e));
            }
            pulled_count += 1;
            files.push(PulledSeedFile {
                name,
                remote_path: src_path.display().to_string(),
                local_path: local_path.display().to_string(),
                sha256: sha,
                bytes: bytes.len(),
                status: "pulled".to_string(),
            });
        }

        let note = if files.is_empty() {
            format!("no .seed or .keys files found under {}", seeds_dir.display())
        } else if dry_run {
            format!("dry-run: inspected {} seed files under {}", files.len(), seeds_dir.display())
        } else {
            format!("pulled {pulled_count} file(s), skipped {skipped_count} unchanged")
        };

        Some(Ok(LabPullReport {
            ok: true,
            target_id: canonical_target,
            kind: TargetKind::DesktopLocal,
            title_id: title_id.to_string(),
            out_dir: out_dir.display().to_string(),
            dry_run,
            files,
            pulled_count,
            skipped_count,
            note,
        }))
    }

    fn pull_logs(
        &self,
        target_id: &str,
        title_id: Option<&str>,
        out_dir: &Path,
        _lines: u32,
        dry_run: bool,
    ) -> Option<Result<LabLogsReport>> {
        let matched = self.specs.iter().find(|s| Self::target_id_for(s) == target_id || s.id == target_id);
        let spec = match matched {
            Some(s) => s,
            None => {
                if target_id.starts_with("desktop-local:") {
                    return Some(Err(Error::Value(format!("desktop target {target_id:?} is not configured"))));
                }
                return None;
            }
        };
        if let Err(msg) = self.validate_spec(spec) {
            return Some(Err(Error::Value(msg)));
        }
        let canonical_target = Self::target_id_for(spec);

        let mut sources = Vec::new();
        for dir in [spec.save_sandbox_dir.join("logs"), spec.save_sandbox_dir.clone()] {
            if let Ok(rd) = std::fs::read_dir(&dir) {
                for entry in rd.flatten() {
                    let p = entry.path();
                    if p.is_file() {
                        let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
                        if name.ends_with(".log") || name.ends_with(".txt") {
                            if let Some(tid) = title_id {
                                let is_generic =
                                    name.eq_ignore_ascii_case("peanuts.log") || name.eq_ignore_ascii_case("logcat.txt");
                                if !is_generic && !name.to_ascii_lowercase().contains(&tid.to_ascii_lowercase()) {
                                    continue;
                                }
                            }
                            sources.push(p);
                        }
                    }
                }
            }
        }
        sources.sort();
        sources.dedup();

        let mut files = Vec::new();
        let mut game_log_path = None;
        let mut logcat_path = None;
        let warnings = Vec::new();

        for src in sources {
            let name = src.file_name().and_then(|n| n.to_str()).unwrap_or("run.log").to_string();
            let bytes = match read(&src) {
                Ok(b) => b,
                Err(e) => return Some(Err(e)),
            };
            let sha = sha256_hex(&bytes);
            let local_path = out_dir.join(&name);
            let local_str = local_path.display().to_string();

            if dry_run {
                files.push(PulledLogFile {
                    name,
                    source: src.display().to_string(),
                    local_path: local_str,
                    sha256: sha,
                    bytes: bytes.len(),
                    status: "planned".to_string(),
                });
                continue;
            }

            if let Err(e) = std::fs::create_dir_all(out_dir).map_err(|e| io_error(out_dir, &e)) {
                return Some(Err(e));
            }
            if let Err(e) = write_atomic(&local_path, &bytes) {
                return Some(Err(e));
            }
            if name.eq_ignore_ascii_case("logcat.txt") {
                if logcat_path.is_none() {
                    logcat_path = Some(local_str.clone());
                }
            } else if game_log_path.is_none() {
                game_log_path = Some(local_str.clone());
            }
            files.push(PulledLogFile {
                name,
                source: src.display().to_string(),
                local_path: local_str,
                sha256: sha,
                bytes: bytes.len(),
                status: "pulled".to_string(),
            });
        }

        Some(Ok(LabLogsReport {
            ok: true,
            target_id: canonical_target,
            kind: TargetKind::DesktopLocal,
            title_id: title_id.map(str::to_string),
            out_dir: out_dir.display().to_string(),
            dry_run,
            logcat_path,
            game_log_path,
            files,
            planned_commands: Vec::new(),
            warnings,
        }))
    }

    fn run_smoke(&self, target_id: &str, opts: &SmokeOptions) -> Option<Result<SmokeReport>> {
        let (norm_title, aspects, duration_secs, mut warnings) = match normalize_smoke_inputs(opts) {
            Ok(v) => v,
            Err(e) => return Some(Err(e)),
        };
        let matched = self.specs.iter().find(|s| Self::target_id_for(s) == target_id || s.id == target_id);
        let spec = match matched {
            Some(s) => s,
            None => {
                if target_id.starts_with("desktop-local:") {
                    return Some(Err(Error::Value(format!("desktop target {target_id:?} is not configured"))));
                }
                return None;
            }
        };
        if let Err(msg) = self.validate_spec(spec) {
            return Some(Err(Error::Value(msg)));
        }

        let canonical_target = Self::target_id_for(spec);
        let save_copy = spec.save_sandbox_dir.join("saves-mistel").join(&norm_title);
        let save_copy_str = save_copy.display().to_string();
        let exe_str = spec.executable.display().to_string();

        let mut planned_commands = Vec::new();
        for aspect in &aspects {
            let aspect_flag =
                if aspect == "16:9" { String::new() } else { format!(" {DM_VK_PICTURE_ASPECT_ENV}={aspect}") };
            planned_commands.push(format!(
                "{DM_SAVE_ENV}={save_copy_str}{aspect_flag} {exe_str} --smoke --title-id {norm_title} --aspect {aspect} --seconds {duration_secs}"
            ));
        }

        if opts.dry_run {
            let runs = planned_smoke_runs(aspects, duration_secs, &norm_title, opts.out_dir.as_ref());
            return Some(Ok(SmokeReport {
                ok: true,
                target_id: canonical_target,
                title_id: norm_title,
                dry_run: true,
                save_isolated: true,
                env_restored: true,
                runs,
                planned_commands,
                warnings,
            }));
        }

        if let Err(e) = std::fs::create_dir_all(&save_copy).map_err(|e| io_error(&save_copy, &e)) {
            return Some(Err(e));
        }
        let orig_save = spec.save_sandbox_dir.join("saves").join(&norm_title);
        if orig_save.is_dir() {
            if let Ok(rd) = std::fs::read_dir(&orig_save) {
                for entry in rd.flatten() {
                    let src = entry.path();
                    if src.is_file() {
                        if let Some(name) = src.file_name() {
                            if let Ok(bytes) = read(&src) {
                                let _ = write_atomic(&save_copy.join(name), &bytes);
                            }
                        }
                    }
                }
            }
        }

        let mut runs = Vec::with_capacity(aspects.len());
        let timeout = Duration::from_secs(u64::from(duration_secs).saturating_add(15));
        for aspect in aspects {
            let dur_str = duration_secs.to_string();
            let save_arg = format!("{DM_SAVE_ENV}={save_copy_str}");
            let aspect_arg = format!("{DM_VK_PICTURE_ASPECT_ENV}={aspect}");
            let mut args: Vec<&str> = vec![
                "--smoke",
                "--title-id",
                &norm_title,
                "--aspect",
                &aspect,
                "--seconds",
                &dur_str,
                "--dm-save",
                &save_arg,
            ];
            if aspect != "16:9" {
                args.push("--dm-aspect");
                args.push(&aspect_arg);
            }
            let out_png = opts
                .out_dir
                .as_ref()
                .map(|d| d.join(format!("smoke-{norm_title}-{}.png", aspect_filename_slug(&aspect))));
            let out_png_str = out_png.as_ref().map(|p| p.display().to_string());
            if let Some(ref png) = out_png_str {
                if let Some(dir) = &opts.out_dir {
                    if let Err(e) = std::fs::create_dir_all(dir).map_err(|e| io_error(dir, &e)) {
                        return Some(Err(e));
                    }
                }
                args.push("--screenshot");
                args.push(png);
            }

            let out = match self.runner.run(&spec.executable, &args, None, timeout) {
                Ok(o) => o,
                Err(e) => return Some(Err(Error::Value(format!("desktop smoke launch failed: {e}")))),
            };
            if !out.ok {
                return Some(Err(Error::Value(format!(
                    "desktop smoke run failed for aspect {aspect}: {}",
                    out.stderr.trim()
                ))));
            }
            let combined_log =
                if out.stderr.trim().is_empty() { out.text() } else { format!("{}\n{}", out.text(), out.stderr) };
            let fps_samples = parse_fps_from_logs(&combined_log);
            let (fps_avg, fps_p1) = summarize_fps(&fps_samples);
            let telemetry = parse_telemetry_from_logs(&combined_log);
            let (missing_shaders, error_lines) = collect_error_and_shader_lines(&combined_log);
            let log_excerpt = smoke_log_excerpt(&combined_log);
            let log_path = if let Some(out_dir) = &opts.out_dir {
                if !combined_log.trim().is_empty() {
                    if let Err(e) = std::fs::create_dir_all(out_dir).map_err(|e| io_error(out_dir, &e)) {
                        return Some(Err(e));
                    }
                    let log_file = out_dir.join(format!("smoke-{norm_title}-{}.log", aspect_filename_slug(&aspect)));
                    if let Err(e) = write_atomic(&log_file, combined_log.as_bytes()) {
                        return Some(Err(e));
                    }
                    Some(log_file)
                } else {
                    None
                }
            } else {
                None
            };
            let screenshot_path = out_png.filter(|p| p.is_file());
            if opts.out_dir.is_some() && screenshot_path.is_none() {
                warnings.push(format!("desktop target did not write screenshot for aspect {aspect}"));
            }

            runs.push(SmokeAspectRun {
                aspect,
                started: true,
                stopped: true,
                duration_secs,
                fps_samples,
                fps_avg,
                fps_p1,
                temp_c_avg: telemetry.temp_c_avg,
                temp_c_peak: telemetry.temp_c_peak,
                power_w_avg: telemetry.power_w_avg,
                cpu_frame_ms: telemetry.cpu_frame_ms,
                gpu_frame_ms: telemetry.gpu_frame_ms,
                ram_peak_mb: telemetry.ram_peak_mb,
                ram_drift_mb_per_min: telemetry.ram_drift_mb_per_min,
                render_passes_avg: telemetry.render_passes_avg,
                missing_shaders,
                error_lines,
                screenshot_path,
                log_path,
                log_excerpt,
            });
        }

        Some(Ok(SmokeReport {
            ok: runs.iter().all(|r| r.started && r.stopped),
            target_id: canonical_target,
            title_id: norm_title,
            dry_run: false,
            save_isolated: true,
            env_restored: true,
            runs,
            planned_commands,
            warnings,
        }))
    }
}

/// Aggregates registered lab backends and validates push/launch targets uniformly.
#[derive(Default)]
pub struct LabRegistry {
    backends: Vec<Box<dyn LabBackend>>,
}

impl LabRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_defaults() -> Self {
        Self::with_adb_path(None)
    }

    /// Creates a registry using the given `adb` binary path (falling back to environment discovery when `None`).
    pub fn with_adb_path(adb_path: Option<PathBuf>) -> Self {
        let mut reg = Self::new();
        reg.register(Box::new(AndroidAdbBackend::with_adb_path(adb_path)));
        reg.register(Box::new(DesktopLocalBackend::from_env()));
        reg
    }

    pub fn register(&mut self, backend: Box<dyn LabBackend>) {
        self.backends.push(backend);
    }

    pub fn list_targets(&self) -> Vec<LabTarget> {
        self.discover().targets
    }

    pub fn discover(&self) -> LabDiscoveryReport {
        let mut report = LabDiscoveryReport::default();
        for backend in &self.backends {
            let (targets, diags) = backend.discover();
            report.targets.extend(targets);
            report.diagnostics.extend(diags);
        }
        report
    }

    pub fn validate_push_target(&self, id: &str) -> Result<TargetValidation> {
        for backend in &self.backends {
            if let Some(res) = backend.validate_push_target(id) {
                return res;
            }
        }
        Err(Error::Value(format!("unknown or unsupported lab target {id:?}")))
    }

    /// Verifies an artifact via [`verify_artifact`] and stages it onto an allowlisted test/dev lab target.
    pub fn push_artifact(&self, target_id: &str, artifact_path: &Path, dry_run: bool) -> Result<LabPushReport> {
        let _validation = self.validate_push_target(target_id)?;

        if let Some(fname) = artifact_path.file_name().and_then(|s| s.to_str()) {
            if is_forbidden_entry(fname) {
                return Err(Error::Value(format!("refusing to push forbidden game file or key {fname:?}")));
            }
        }
        let verify = verify_artifact(artifact_path, None, None)?;
        if !verify.ok {
            return Err(Error::Value(format!(
                "refusing to push invalid or tampered artifact {}: {}",
                artifact_path.display(),
                verify.errors.join("; ")
            )));
        }
        let bytes = read(artifact_path)?;

        for backend in &self.backends {
            if let Some(res) = backend.push_artifact(target_id, artifact_path, &verify, &bytes, dry_run) {
                return res;
            }
        }
        Err(Error::Value(format!("unknown or unsupported lab target {target_id:?}")))
    }

    /// Discovers and pulls `.seed` / `.keys` prewarm files for `title_id` from an allowlisted lab target.
    pub fn pull_seeds(&self, target_id: &str, title_id: &str, out_dir: &Path, dry_run: bool) -> Result<LabPullReport> {
        let norm_title = check_title_id(title_id)?;
        let _validation = self.validate_push_target(target_id)?;

        for backend in &self.backends {
            if let Some(res) = backend.pull_seeds(target_id, &norm_title, out_dir, dry_run) {
                return res;
            }
        }
        Err(Error::Value(format!("unknown or unsupported lab target {target_id:?}")))
    }

    /// Pulls device logcat and Peanuts runtime logs from an allowlisted test-lab target.
    pub fn pull_logs(
        &self,
        target_id: &str,
        title_id: Option<&str>,
        out_dir: &Path,
        lines: u32,
        dry_run: bool,
    ) -> Result<LabLogsReport> {
        let norm_title = title_id.map(check_title_id).transpose()?;
        let _validation = self.validate_push_target(target_id)?;

        for backend in &self.backends {
            if let Some(res) = backend.pull_logs(target_id, norm_title.as_deref(), out_dir, lines, dry_run) {
                return res;
            }
        }
        Err(Error::Value(format!("unknown or unsupported lab target {target_id:?}")))
    }

    /// Runs a safe, save-isolated smoke session across one or more aspects on an allowlisted lab target.
    pub fn run_smoke(&self, target_id: &str, opts: &SmokeOptions) -> Result<SmokeReport> {
        let _norm_title = validate_title_id(&opts.title_id)?;
        let _validation = self.validate_push_target(target_id)?;

        for backend in &self.backends {
            if let Some(res) = backend.run_smoke(target_id, opts) {
                return res;
            }
        }
        Err(Error::Value(format!("unknown or unsupported lab target {target_id:?}")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    type RecordedCalls = std::sync::Mutex<Vec<(Vec<String>, Option<Vec<u8>>)>>;

    struct FakeRunner {
        replies: Vec<(Vec<&'static str>, CommandOutput)>,
        calls: RecordedCalls,
    }

    impl FakeRunner {
        fn new(replies: Vec<(Vec<&'static str>, CommandOutput)>) -> Self {
            Self { replies, calls: std::sync::Mutex::new(Vec::new()) }
        }
    }

    impl CommandRunner for FakeRunner {
        fn run(
            &self,
            _program: &Path,
            args: &[&str],
            stdin: Option<&[u8]>,
            _timeout: Duration,
        ) -> std::result::Result<CommandOutput, String> {
            self.calls
                .lock()
                .unwrap()
                .push((args.iter().map(|s| (*s).to_string()).collect(), stdin.map(|b| b.to_vec())));
            let joined = args.join(" ");
            for (needles, out) in &self.replies {
                if needles.iter().all(|n| joined.contains(n)) {
                    return Ok(out.clone());
                }
            }
            Err(format!("unexpected adb call: {joined}"))
        }
    }

    #[test]
    fn android_allowlist_refuses_release_and_unknown_packages() {
        assert!(check_android_package(ANDROID_TEST_BUILD).is_ok());
        assert!(check_android_package(ANDROID_DEV_BUILD).is_ok());

        let release_err = check_android_package(ANDROID_RELEASE_BUILD).unwrap_err();
        assert!(release_err.to_string().contains("release build"));

        let unknown_err = check_android_package("com.example.other").unwrap_err();
        assert!(unknown_err.to_string().contains("not an allowlisted"));
    }

    #[test]
    fn android_backend_handles_missing_adb_cleanly() {
        let backend = AndroidAdbBackend::with_runner(None, Arc::new(FakeRunner::new(Vec::new())));
        let (targets, diags) = backend.discover();
        assert!(targets.is_empty());
        assert_eq!(diags.len(), 1);
        assert!(diags[0].contains("not found"));
    }

    #[test]
    fn android_backend_discovers_and_enforces_release_refusal() {
        let devices_out = "List of devices attached\n\
            SYNTH0001TEST device usb:1-1 product:handheld model:Test_Handheld device:handheld transport_id:1\n";
        let about_out = "\
            maker=TestVendor\n\
            model=Test Handheld\n\
            android=13\n\
            pkg=dev.nxnative.android.peanuts\n\
            versionName=0.3.0\n\
            pkgFlags=[ HAS_CODE ALLOW_CLEAR_USER_DATA ]\n\
            pkg=dev.nxnative.android.test.peanuts\n\
            versionName=0.3.0-test\n\
            pkgFlags=[ DEBUGGABLE HAS_CODE ALLOW_CLEAR_USER_DATA ]\n";

        let runner = Arc::new(FakeRunner::new(vec![
            (
                vec!["devices", "-l"],
                CommandOutput { ok: true, stdout: devices_out.as_bytes().to_vec(), stderr: String::new() },
            ),
            (
                vec!["exec-out"],
                CommandOutput { ok: true, stdout: about_out.as_bytes().to_vec(), stderr: String::new() },
            ),
        ]));
        let mut reg = LabRegistry::new();
        reg.register(Box::new(AndroidAdbBackend::with_runner(Some(PathBuf::from("adb")), runner)));

        let targets = reg.list_targets();
        assert_eq!(targets.len(), 2);

        let release_target = targets.iter().find(|t| t.target == ANDROID_RELEASE_BUILD).unwrap();
        assert!(!release_target.usable);
        assert!(release_target.reason.as_deref().unwrap().contains("release build"));

        let test_target = targets.iter().find(|t| t.target == ANDROID_TEST_BUILD).unwrap();
        assert!(test_target.usable);
        assert_eq!(test_target.save_isolation.env_var, "DM_SAVE");
        assert!(test_target.save_isolation.isolated);

        assert!(reg.validate_push_target("android-adb:SYNTH0001TEST:dev.nxnative.android.peanuts").is_err());
        assert!(reg.validate_push_target("dev.nxnative.android.peanuts").is_err());
        let ok = reg.validate_push_target("android-adb:SYNTH0001TEST:dev.nxnative.android.test.peanuts").unwrap();
        assert!(ok.allowed);
        assert_eq!(ok.save_isolation.env_var, "DM_SAVE");
    }

    #[test]
    fn desktop_backend_validates_test_only_and_save_sandbox() {
        let dir = std::env::temp_dir().join(format!("mistel-lab-desktop-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let sandbox = dir.join("save-sandbox");
        std::fs::create_dir_all(&sandbox).unwrap();
        let exe = dir.join("pc-runtime-test.bin");
        std::fs::write(&exe, b"synthetic runtime").unwrap();

        let specs = vec![
            DesktopTargetSpec {
                id: "pc-test".to_string(),
                label: "PC Native Test".to_string(),
                executable: exe.clone(),
                save_sandbox_dir: sandbox.clone(),
                arch: "x86_64".to_string(),
                test_only: true,
            },
            DesktopTargetSpec {
                id: "pc-prod".to_string(),
                label: "PC Native Prod".to_string(),
                executable: exe.clone(),
                save_sandbox_dir: sandbox,
                arch: "x86_64".to_string(),
                test_only: false,
            },
        ];

        let mut reg = LabRegistry::new();
        reg.register(Box::new(DesktopLocalBackend::new(specs)));

        let targets = reg.list_targets();
        assert_eq!(targets.len(), 2);
        assert!(targets[0].usable);
        assert_eq!(targets[0].save_isolation.env_var, "DM_SAVE");
        assert!(!targets[1].usable);

        assert!(reg.validate_push_target("desktop-local:pc-test").unwrap().allowed);
        assert!(reg.validate_push_target("desktop-local:pc-prod").is_err());
        assert!(reg.validate_push_target("desktop-local:missing").is_err());

        std::fs::remove_dir_all(&dir).unwrap();
    }

    fn write_valid_synthetic_mncf(path: &Path) -> Vec<u8> {
        let body = b"format = \"mncf/1\"\n\
name = \"Synthetic Lab Test\"\n\n\
[game]\n\
platform = \"switch\"\n\
id = \"0100000000ABC000\"\n\n\
[[cheat]]\n\
id = \"coins\"\n\
name = \"Coins\"\n\n\
[[cheat.write]]\n\
at = { region = \"heap\", offset = 0x0 }\n\
type = \"u32\"\n\
value = 999\n";
        std::fs::write(path, body).unwrap();
        body.to_vec()
    }

    fn write_tampered_synthetic_pnk(path: &Path) {
        let bytes = mncf::zip::write_stored(&[
            (
                "kit.toml",
                b"format = \"pnk/1\"\n\
id = \"peanuts/0100000000abc000\"\n\
title_id = \"0100000000ABC000\"\n\
name = \"Bad Kit\"\n\
version = \"1.0.0\"\n\
[abi]\ncore_api = 2\nmin_app = \"0.3.0\"\nprofile_schema = 8\nshader_chain = 2\n\
[game]\nprogram_id = \"0100000000ABC000\"\nengine = \"ue4\"\n\
[capabilities]\nruntime_tuning = true\n\
[modules]\nprofile = { sha256 = \"0000000000000000000000000000000000000000000000000000000000000000\", impact = \"code\" }\n",
            ),
            ("profile/game.tsv", b"tampered"),
        ]);
        std::fs::write(path, bytes).unwrap();
    }

    #[test]
    fn android_push_artifact_and_pull_seeds_enforce_allowlist_and_sha256() {
        let dir = std::env::temp_dir().join(format!("mistel-lab-adb-push-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let artifact = dir.join("synthetic.mncf");
        let artifact_bytes = write_valid_synthetic_mncf(&artifact);
        let art_sha = sha256_hex(&artifact_bytes);
        let tampered_pnk = dir.join("tampered.pnk");
        write_tampered_synthetic_pnk(&tampered_pnk);

        let devices_out = "List of devices attached\n\
            SYNTH0001TEST device usb:1-1 product:handheld model:Test_Handheld device:handheld transport_id:1\n";
        let about_out = "\
            maker=TestVendor\n\
            model=Test Handheld\n\
            android=13\n\
            pkg=dev.nxnative.android.peanuts\n\
            versionName=0.3.0\n\
            pkgFlags=[ HAS_CODE ALLOW_CLEAR_USER_DATA ]\n\
            pkg=dev.nxnative.android.test.peanuts\n\
            versionName=0.3.0-test\n\
            pkgFlags=[ DEBUGGABLE HAS_CODE ALLOW_CLEAR_USER_DATA ]\n";

        let seed_bytes = b"SYNTHETIC_PREWARM_SEED_DATA_V1";
        let seed_sha = sha256_hex(seed_bytes);
        let seed_listing = format!("{seed_sha}  files/seeds/0100000000ABC000/prewarm.seed\n");

        let runner = Arc::new(FakeRunner::new(vec![
            (
                vec!["devices", "-l"],
                CommandOutput { ok: true, stdout: devices_out.as_bytes().to_vec(), stderr: String::new() },
            ),
            (vec!["getprop"], CommandOutput { ok: true, stdout: about_out.as_bytes().to_vec(), stderr: String::new() }),
            (
                vec!["exec-in", "cat > /data/local/tmp/mistel-stage-"],
                CommandOutput { ok: true, stdout: Vec::new(), stderr: String::new() },
            ),
            (
                vec!["sha256sum", "/data/local/tmp/mistel-stage-"],
                CommandOutput {
                    ok: true,
                    stdout: format!("{art_sha}  /data/local/tmp/mistel-stage-{}\n", &art_sha[..12]).into_bytes(),
                    stderr: String::new(),
                },
            ),
            (
                vec!["run-as", "dev.nxnative.android.test.peanuts", "files/incoming/synthetic.mncf"],
                CommandOutput { ok: true, stdout: b"@@written\n".to_vec(), stderr: String::new() },
            ),
            (
                vec!["rm -f /data/local/tmp/mistel-stage-"],
                CommandOutput { ok: true, stdout: Vec::new(), stderr: String::new() },
            ),
            (
                vec!["run-as", "dev.nxnative.android.test.peanuts", "ls -1"],
                CommandOutput { ok: true, stdout: seed_listing.into_bytes(), stderr: String::new() },
            ),
            (
                vec!["run-as", "dev.nxnative.android.test.peanuts", "cat files/seeds/0100000000ABC000/prewarm.seed"],
                CommandOutput { ok: true, stdout: seed_bytes.to_vec(), stderr: String::new() },
            ),
        ]));

        let mut reg = LabRegistry::new();
        reg.register(Box::new(AndroidAdbBackend::with_runner(
            Some(PathBuf::from("adb")),
            Arc::clone(&runner) as Arc<dyn CommandRunner>,
        )));

        let test_target = "android-adb:SYNTH0001TEST:dev.nxnative.android.test.peanuts";
        let release_target = "android-adb:SYNTH0001TEST:dev.nxnative.android.peanuts";
        let out_seeds = dir.join("pulled-seeds");

        let rel_push_err = reg.push_artifact(release_target, &artifact, false).unwrap_err();
        assert!(rel_push_err.to_string().contains("release build"));
        let rel_pull_err = reg.pull_seeds(release_target, "0100000000ABC000", &out_seeds, false).unwrap_err();
        assert!(rel_pull_err.to_string().contains("release build"));

        let bad_art_err = reg.push_artifact(test_target, &tampered_pnk, false).unwrap_err();
        assert!(bad_art_err.to_string().contains("invalid or tampered artifact"));

        let dry_push = reg.push_artifact(test_target, &artifact, true).unwrap();
        assert!(dry_push.ok && dry_push.dry_run && !dry_push.pushed);
        assert_eq!(dry_push.sha256, art_sha);
        assert!(dry_push.destination.contains("files/incoming/synthetic.mncf"));
        assert!(!runner.calls.lock().unwrap().iter().any(|(a, _)| a.iter().any(|s| s == "exec-in")));

        let pushed = reg.push_artifact(test_target, &artifact, false).unwrap();
        assert!(pushed.ok && pushed.pushed && !pushed.dry_run);
        assert_eq!(pushed.sha256, art_sha);
        {
            let calls = runner.calls.lock().unwrap();
            let exec_in_call = calls.iter().find(|(a, _)| a.iter().any(|s| s == "exec-in")).unwrap();
            assert_eq!(exec_in_call.1.as_deref(), Some(artifact_bytes.as_slice()));
            assert!(calls.iter().any(|(a, _)| a.join(" ").contains("sha256sum /data/local/tmp/mistel-stage-")));
            assert!(calls.iter().any(|(a, _)| a.join(" ").contains("run-as dev.nxnative.android.test.peanuts")));
            assert!(calls.iter().any(|(a, _)| a.join(" ").contains("rm -f /data/local/tmp/mistel-stage-")));
        }

        let pull1 = reg.pull_seeds(test_target, "0100000000abc000", &out_seeds, false).unwrap();
        assert!(pull1.ok);
        assert_eq!(pull1.title_id, "0100000000ABC000");
        assert_eq!(pull1.pulled_count, 1);
        assert_eq!(pull1.skipped_count, 0);
        assert_eq!(pull1.files[0].status, "pulled");
        assert_eq!(std::fs::read(out_seeds.join("prewarm.seed")).unwrap(), seed_bytes);

        let pull2 = reg.pull_seeds(test_target, "0100000000ABC000", &out_seeds, false).unwrap();
        assert_eq!(pull2.pulled_count, 0);
        assert_eq!(pull2.skipped_count, 1);
        assert_eq!(pull2.files[0].status, "skipped_unchanged");

        assert!(reg.pull_seeds(test_target, "bad-title", &out_seeds, false).is_err());

        let mismatch_runner = Arc::new(FakeRunner::new(vec![
            (
                vec!["devices", "-l"],
                CommandOutput { ok: true, stdout: devices_out.as_bytes().to_vec(), stderr: String::new() },
            ),
            (vec!["getprop"], CommandOutput { ok: true, stdout: about_out.as_bytes().to_vec(), stderr: String::new() }),
            (vec!["exec-in"], CommandOutput { ok: true, stdout: Vec::new(), stderr: String::new() }),
            (
                vec!["sha256sum"],
                CommandOutput {
                    ok: true,
                    stdout: format!("{}  stage\n", "0".repeat(64)).into_bytes(),
                    stderr: String::new(),
                },
            ),
            (
                vec!["rm -f /data/local/tmp/mistel-stage-"],
                CommandOutput { ok: true, stdout: Vec::new(), stderr: String::new() },
            ),
        ]));
        let mut bad_reg = LabRegistry::new();
        bad_reg.register(Box::new(AndroidAdbBackend::with_runner(
            Some(PathBuf::from("adb")),
            Arc::clone(&mismatch_runner) as Arc<dyn CommandRunner>,
        )));
        let err = bad_reg.push_artifact(test_target, &artifact, false).unwrap_err();
        assert!(err.to_string().contains("SHA-256 mismatch"));
        assert!(!mismatch_runner.calls.lock().unwrap().iter().any(|(a, _)| a.join(" ").contains("run-as")));
        assert!(mismatch_runner.calls.lock().unwrap().iter().any(|(a, _)| a.join(" ").contains("rm -f")));

        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn desktop_backend_push_artifact_and_pull_seeds_end_to_end() {
        let dir = std::env::temp_dir().join(format!("mistel-lab-desktop-e2e-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let sandbox = dir.join("save-sandbox");
        let seeds_dir = sandbox.join("seeds").join("0100000000ABC000");
        std::fs::create_dir_all(&seeds_dir).unwrap();
        let save_file = sandbox.join("save.dat");
        std::fs::write(&save_file, b"PLAYER_SAVE_DO_NOT_TOUCH").unwrap();
        std::fs::write(seeds_dir.join("alpha.seed"), b"ALPHA_SEED_V1").unwrap();

        let exe = dir.join("pc-runtime-test.bin");
        std::fs::write(&exe, b"synthetic runtime").unwrap();
        let artifact = dir.join("patch.mncf");
        let artifact_bytes = write_valid_synthetic_mncf(&artifact);

        let mut reg = LabRegistry::new();
        reg.register(Box::new(DesktopLocalBackend::new(vec![DesktopTargetSpec {
            id: "pc-test".to_string(),
            label: "PC Native Test".to_string(),
            executable: exe,
            save_sandbox_dir: sandbox.clone(),
            arch: "x86_64".to_string(),
            test_only: true,
        }])));

        let pushed = reg.push_artifact("desktop-local:pc-test", &artifact, false).unwrap();
        assert!(pushed.ok && pushed.pushed);
        assert_eq!(std::fs::read(sandbox.join("incoming").join("patch.mncf")).unwrap(), artifact_bytes);
        assert_eq!(std::fs::read(&save_file).unwrap(), b"PLAYER_SAVE_DO_NOT_TOUCH");

        let out_dir = dir.join("out-seeds");
        let dry_pull = reg.pull_seeds("desktop-local:pc-test", "0100000000abc000", &out_dir, true).unwrap();
        assert_eq!(dry_pull.files.len(), 1);
        assert_eq!(dry_pull.files[0].status, "planned");
        assert!(!out_dir.join("alpha.seed").exists());

        let pull1 = reg.pull_seeds("desktop-local:pc-test", "0100000000abc000", &out_dir, false).unwrap();
        assert_eq!(pull1.pulled_count, 1);
        assert_eq!(pull1.skipped_count, 0);
        assert_eq!(std::fs::read(out_dir.join("alpha.seed")).unwrap(), b"ALPHA_SEED_V1");

        let pull2 = reg.pull_seeds("desktop-local:pc-test", "0100000000ABC000", &out_dir, false).unwrap();
        assert_eq!(pull2.pulled_count, 0);
        assert_eq!(pull2.skipped_count, 1);
        assert_eq!(pull2.files[0].status, "skipped_unchanged");

        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn smoke_parsers_extract_fps_shaders_and_errors() {
        let log = "\
12-06 14:02:11.123 I/nxnative( 4242): [dm] cheats: 6 cheats (1 master, 2 on, 0 broken, 6 runnable)
12-06 14:02:12.001 W/nxnative( 4242): [dm] [RED] cheat \"Jump\": code mismatch, turning it off
12-06 14:02:15.000 I/nxnative( 4242): [vk] ctl: stats at frame 1200, last 60 frames: 60.0 fps (60.0 presented)
12-06 14:02:20.000 I/nxnative( 4242): [vk] ctl: stats at frame 1500, last 60 frames: 58.0 fps (58.0 presented)
12-06 14:02:25.000 E/nxnative( 4242): [vk] missing shader 0123456789abcdef
12-06 14:02:26.000 I/nxnative( 4242): [vk] fps=62.0
";
        let fps = parse_fps_from_logs(log);
        assert_eq!(fps, vec![60.0, 58.0, 62.0]);
        let (avg, p1) = summarize_fps(&fps);
        assert_eq!(avg, Some(60.0));
        assert_eq!(p1, Some(58.0));

        let (shaders, errs) = collect_error_and_shader_lines(log);
        assert_eq!(shaders.len(), 1);
        assert!(shaders[0].contains("missing shader 0123456789abcdef"));
        assert_eq!(errs.len(), 2);
        assert!(errs[0].contains("[RED]"));
        assert!(errs[1].contains("E/nxnative"));

        let telemetry = parse_telemetry_from_logs(
            "stats temp_c=44.2 power_w=5.10 cpu_ms=7.5 gpu_ms=11.2 ram_mb=1780 ram_drift=0.08 render_passes=14\n\
             stats temp_c=45.4 temp_c_peak=46.1 power_w=5.30 ram_mb=1810 render_passes=16\n",
        );
        assert_eq!(telemetry.temp_c_avg, Some(44.8));
        assert_eq!(telemetry.temp_c_peak, Some(46.1));
        assert_eq!(telemetry.power_w_avg, Some(5.2));
        assert_eq!(telemetry.cpu_frame_ms, Some(7.5));
        assert_eq!(telemetry.gpu_frame_ms, Some(11.2));
        assert_eq!(telemetry.ram_peak_mb, Some(1810.0));
        assert_eq!(telemetry.ram_drift_mb_per_min, Some(0.08));
        assert_eq!(telemetry.render_passes_avg, Some(15.0));
    }

    #[test]
    fn android_run_smoke_enforces_allowlist_and_restores_env_on_success_and_failure() {
        struct StatefulSmokeAdb {
            env_file: std::sync::Mutex<Option<String>>,
            staged_bytes: std::sync::Mutex<Option<Vec<u8>>>,
            play_env_snapshots: std::sync::Mutex<Vec<String>>,
            calls: RecordedCalls,
            fail_on_stats: bool,
            log_text: String,
        }

        impl CommandRunner for StatefulSmokeAdb {
            fn run(
                &self,
                _program: &Path,
                args: &[&str],
                stdin: Option<&[u8]>,
                _timeout: Duration,
            ) -> std::result::Result<CommandOutput, String> {
                self.calls
                    .lock()
                    .unwrap()
                    .push((args.iter().map(|s| (*s).to_string()).collect(), stdin.map(|b| b.to_vec())));
                let joined = args.join(" ");

                if joined.contains("devices -l") {
                    return Ok(CommandOutput {
                        ok: true,
                        stdout: b"List of devices attached\nSYNTH0001TEST device model:Test\n".to_vec(),
                        stderr: String::new(),
                    });
                }
                if joined.contains("getprop") {
                    return Ok(CommandOutput {
                        ok: true,
                        stdout: b"pkg=dev.nxnative.android.peanuts\npkgFlags=[ HAS_CODE ]\n\
                                  pkg=dev.nxnative.android.test.peanuts\npkgFlags=[ DEBUGGABLE ]\n"
                            .to_vec(),
                        stderr: String::new(),
                    });
                }
                if joined.contains("echo @@there") && joined.contains("echo @@absent") {
                    let guard = self.env_file.lock().unwrap();
                    let out = match guard.as_deref() {
                        Some(body) => format!("@@there\n{body}"),
                        None => "@@absent\n".to_string(),
                    };
                    return Ok(CommandOutput { ok: true, stdout: out.into_bytes(), stderr: String::new() });
                }
                if joined.contains("echo @@copied") {
                    return Ok(CommandOutput { ok: true, stdout: b"@@copied\n".to_vec(), stderr: String::new() });
                }
                if joined.contains("exec-in") && joined.contains("/data/local/tmp/mistel-env-") {
                    *self.staged_bytes.lock().unwrap() = stdin.map(|b| b.to_vec());
                    return Ok(CommandOutput { ok: true, stdout: Vec::new(), stderr: String::new() });
                }
                if joined.contains("sha256sum /data/local/tmp/mistel-env-") {
                    let data = self.staged_bytes.lock().unwrap().clone().unwrap_or_default();
                    let sha = sha256_hex(&data);
                    return Ok(CommandOutput {
                        ok: true,
                        stdout: format!("{sha}  staged\n").into_bytes(),
                        stderr: String::new(),
                    });
                }
                if joined.contains("rm -f /data/local/tmp/mistel-env-") {
                    *self.staged_bytes.lock().unwrap() = None;
                    return Ok(CommandOutput { ok: true, stdout: Vec::new(), stderr: String::new() });
                }
                if joined.contains(".mistel") && joined.contains("echo @@ok") {
                    let data = self.staged_bytes.lock().unwrap().clone().unwrap_or_default();
                    *self.env_file.lock().unwrap() = Some(String::from_utf8_lossy(&data).into_owned());
                    return Ok(CommandOutput { ok: true, stdout: b"@@ok\n".to_vec(), stderr: String::new() });
                }
                if joined.contains("rm -f /sdcard/Android/data/") && joined.contains("echo @@ok") {
                    *self.env_file.lock().unwrap() = None;
                    return Ok(CommandOutput { ok: true, stdout: b"@@ok\n".to_vec(), stderr: String::new() });
                }
                if joined.contains("am start") && joined.contains("-e cmd play") {
                    let snap = self.env_file.lock().unwrap().clone().unwrap_or_default();
                    self.play_env_snapshots.lock().unwrap().push(snap);
                    return Ok(CommandOutput {
                        ok: true,
                        stdout: b"Starting: Intent\n".to_vec(),
                        stderr: String::new(),
                    });
                }
                if joined.contains("am start") && joined.contains("-e do ctl -e line stats") {
                    if self.fail_on_stats {
                        return Ok(CommandOutput {
                            ok: false,
                            stdout: b"Error: control command failed\n".to_vec(),
                            stderr: "control failure".to_string(),
                        });
                    }
                    return Ok(CommandOutput {
                        ok: true,
                        stdout: b"Starting: Intent\n".to_vec(),
                        stderr: String::new(),
                    });
                }
                if joined.contains("logcat -d") {
                    return Ok(CommandOutput {
                        ok: true,
                        stdout: self.log_text.as_bytes().to_vec(),
                        stderr: String::new(),
                    });
                }
                if joined.contains("screencap -p") {
                    return Ok(CommandOutput {
                        ok: true,
                        stdout: b"\x89PNG\r\n\x1a\nSYNTH".to_vec(),
                        stderr: String::new(),
                    });
                }
                if joined.contains("am start") && joined.contains("-e do stop -e confirm true") {
                    return Ok(CommandOutput {
                        ok: true,
                        stdout: b"Starting: Intent\n".to_vec(),
                        stderr: String::new(),
                    });
                }
                Err(format!("unexpected adb call: {joined}"))
            }
        }

        let dir = std::env::temp_dir().join(format!("mistel-lab-smoke-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let out_dir = dir.join("shots");

        let sample_log = "\
12-06 14:02:11.123 I/nxnative( 4242): [vk] ctl: stats at frame 600, last 60 frames: 60.0 fps
12-06 14:02:15.123 I/nxnative( 4242): [vk] ctl: stats at frame 900, last 60 frames: 58.0 fps
12-06 14:02:18.000 E/nxnative( 4242): [vk] missing shader deadbeef00001111
12-06 14:02:19.000 W/nxnative( 4242): [dm] [RED] cheat \"Speed\": expect mismatch
";

        let runner = Arc::new(StatefulSmokeAdb {
            env_file: std::sync::Mutex::new(Some("CUSTOM_FLAG=1\n".to_string())),
            staged_bytes: std::sync::Mutex::new(None),
            play_env_snapshots: std::sync::Mutex::new(Vec::new()),
            calls: std::sync::Mutex::new(Vec::new()),
            fail_on_stats: false,
            log_text: sample_log.to_string(),
        });

        let mut reg = LabRegistry::new();
        reg.register(Box::new(
            AndroidAdbBackend::with_runner(Some(PathBuf::from("adb")), Arc::clone(&runner) as Arc<dyn CommandRunner>)
                .with_no_sleep(),
        ));

        let release_target = "android-adb:SYNTH0001TEST:dev.nxnative.android.peanuts";
        let test_target = "android-adb:SYNTH0001TEST:dev.nxnative.android.test.peanuts";

        // 1. Unconditionally refuse release build even in dry_run.
        for dry_run in [true, false] {
            let err = reg
                .run_smoke(
                    release_target,
                    &SmokeOptions {
                        title_id: "0100000000ABC000".to_string(),
                        aspects: vec!["16:9".to_string()],
                        seconds: 5,
                        out_dir: None,
                        dry_run,
                    },
                )
                .unwrap_err();
            assert!(err.to_string().contains("release build"));
        }

        // 2. Dry run computes planned commands without mutating device state.
        let dry = reg
            .run_smoke(
                test_target,
                &SmokeOptions {
                    title_id: "0100000000abc000".to_string(),
                    aspects: vec!["16:9".to_string(), "20:9".to_string()],
                    seconds: 10,
                    out_dir: Some(out_dir.clone()),
                    dry_run: true,
                },
            )
            .unwrap();
        assert!(dry.ok && dry.dry_run && dry.save_isolated && dry.env_restored);
        assert_eq!(dry.title_id, "0100000000ABC000");
        assert_eq!(dry.runs.len(), 2);
        assert!(dry.planned_commands.iter().any(|c| c.contains("cmd play")));
        assert!(dry.planned_commands.iter().any(|c| c.contains("do ctl -e line stats")));
        assert!(dry.planned_commands.iter().any(|c| c.contains("do stop -e confirm true")));
        assert_eq!(runner.env_file.lock().unwrap().as_deref(), Some("CUSTOM_FLAG=1\n"));
        assert!(runner.play_env_snapshots.lock().unwrap().is_empty());

        // 3. Live multi-aspect run: isolates DM_SAVE, sets DM_VK_PICTURE_ASPECT only for non-16:9,
        //    collects FPS/errors/screenshots, and restores original env-<title_id>.txt.
        let live = reg
            .run_smoke(
                test_target,
                &SmokeOptions {
                    title_id: "0100000000abc000".to_string(),
                    aspects: vec!["16:9".to_string(), "20:9".to_string()],
                    seconds: 5,
                    out_dir: Some(out_dir.clone()),
                    dry_run: false,
                },
            )
            .unwrap();
        assert!(live.ok && !live.dry_run && live.save_isolated && live.env_restored);
        assert_eq!(live.runs.len(), 2);
        assert_eq!(live.runs[0].aspect, "16:9");
        assert!(live.runs[0].started && live.runs[0].stopped);
        assert_eq!(live.runs[0].fps_avg, Some(59.0));
        assert_eq!(live.runs[0].fps_p1, Some(58.0));
        assert_eq!(live.runs[0].missing_shaders.len(), 1);
        assert_eq!(live.runs[0].error_lines.len(), 2);
        assert_eq!(
            live.runs[0].screenshot_path.as_deref(),
            Some(out_dir.join("smoke-0100000000ABC000-16x9.png").as_path())
        );
        assert_eq!(
            live.runs[1].screenshot_path.as_deref(),
            Some(out_dir.join("smoke-0100000000ABC000-20x9.png").as_path())
        );
        assert!(out_dir.join("smoke-0100000000ABC000-16x9.png").is_file());
        assert!(out_dir.join("smoke-0100000000ABC000-20x9.png").is_file());

        let snaps = runner.play_env_snapshots.lock().unwrap();
        assert_eq!(snaps.len(), 2);
        assert!(snaps[0].contains("CUSTOM_FLAG=1"));
        assert!(snaps[0].contains(
            "DM_SAVE=/sdcard/Android/data/dev.nxnative.android.test.peanuts/files/saves-mistel/0100000000ABC000"
        ));
        assert!(!snaps[0].contains("DM_VK_PICTURE_ASPECT"));
        assert!(snaps[1].contains("DM_VK_PICTURE_ASPECT=20:9"));
        assert_eq!(runner.env_file.lock().unwrap().as_deref(), Some("CUSTOM_FLAG=1\n"));

        // 4. Mid-run control failure: stops running game and restores env-<title_id>.txt
        //    (tested both when env existed and when env was originally absent).
        for initial_env in [Some("KEEP_ME=true\n".to_string()), None] {
            let fail_runner = Arc::new(StatefulSmokeAdb {
                env_file: std::sync::Mutex::new(initial_env.clone()),
                staged_bytes: std::sync::Mutex::new(None),
                play_env_snapshots: std::sync::Mutex::new(Vec::new()),
                calls: std::sync::Mutex::new(Vec::new()),
                fail_on_stats: true,
                log_text: String::new(),
            });
            let mut fail_reg = LabRegistry::new();
            fail_reg.register(Box::new(
                AndroidAdbBackend::with_runner(
                    Some(PathBuf::from("adb")),
                    Arc::clone(&fail_runner) as Arc<dyn CommandRunner>,
                )
                .with_no_sleep(),
            ));
            let err = fail_reg
                .run_smoke(
                    test_target,
                    &SmokeOptions {
                        title_id: "0100000000ABC000".to_string(),
                        aspects: vec!["20:9".to_string()],
                        seconds: 5,
                        out_dir: None,
                        dry_run: false,
                    },
                )
                .unwrap_err();
            assert!(err.to_string().contains("control stats failed"), "got: {err}");
            assert_eq!(*fail_runner.env_file.lock().unwrap(), initial_env);
            assert!(fail_runner
                .calls
                .lock()
                .unwrap()
                .iter()
                .any(|(a, _)| a.join(" ").contains("-e do stop -e confirm true")));
        }

        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn desktop_run_smoke_dry_run_and_live_with_isolated_sandbox() {
        let dir = std::env::temp_dir().join(format!("mistel-lab-desktop-smoke-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let sandbox = dir.join("sandbox");
        let orig_save = sandbox.join("saves").join("0100000000ABC000");
        std::fs::create_dir_all(&orig_save).unwrap();
        std::fs::write(orig_save.join("slot0.sav"), b"PLAYER_ORIG_SAVE").unwrap();
        let exe = dir.join("pc-runtime-test.bin");
        std::fs::write(&exe, b"synthetic runtime").unwrap();

        let runner = Arc::new(FakeRunner::new(vec![(
            vec!["--smoke"],
            CommandOutput {
                ok: true,
                stdout: b"[vk] ctl: stats: 60.0 fps\n[vk] ctl: stats: 57.0 fps\n".to_vec(),
                stderr: String::new(),
            },
        )]));

        let mut reg = LabRegistry::new();
        reg.register(Box::new(DesktopLocalBackend::with_runner(
            vec![DesktopTargetSpec {
                id: "pc-test".to_string(),
                label: "PC Test".to_string(),
                executable: exe,
                save_sandbox_dir: sandbox.clone(),
                arch: "x86_64".to_string(),
                test_only: true,
            }],
            Arc::clone(&runner) as Arc<dyn CommandRunner>,
        )));

        let dry = reg
            .run_smoke(
                "desktop-local:pc-test",
                &SmokeOptions {
                    title_id: "0100000000ABC000".to_string(),
                    aspects: vec!["16:9".to_string(), "20:9".to_string()],
                    seconds: 200,
                    out_dir: None,
                    dry_run: true,
                },
            )
            .unwrap();
        assert!(dry.ok && dry.dry_run && dry.save_isolated && dry.env_restored);
        assert_eq!(dry.runs[0].duration_secs, MAX_SMOKE_SECONDS);
        assert!(!dry.warnings.is_empty());
        assert!(dry.planned_commands[1].contains("DM_VK_PICTURE_ASPECT=20:9"));
        assert!(runner.calls.lock().unwrap().is_empty());

        let live = reg
            .run_smoke(
                "desktop-local:pc-test",
                &SmokeOptions {
                    title_id: "0100000000abc000".to_string(),
                    aspects: vec!["20:9".to_string()],
                    seconds: 5,
                    out_dir: None,
                    dry_run: false,
                },
            )
            .unwrap();
        assert!(live.ok && !live.dry_run && live.save_isolated && live.env_restored);
        assert_eq!(live.runs[0].fps_avg, Some(58.5));
        assert_eq!(live.runs[0].fps_p1, Some(57.0));
        assert_eq!(
            std::fs::read(sandbox.join("saves-mistel").join("0100000000ABC000").join("slot0.sav")).unwrap(),
            b"PLAYER_ORIG_SAVE"
        );
        assert_eq!(std::fs::read(orig_save.join("slot0.sav")).unwrap(), b"PLAYER_ORIG_SAVE");

        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn registry_with_adb_path_preserves_release_guard() {
        let reg = LabRegistry::with_adb_path(Some(PathBuf::from("/custom/platform-tools/adb")));
        let err = reg.validate_push_target("android-adb:ABC123:dev.nxnative.android.peanuts").unwrap_err();
        assert!(err.to_string().contains(ANDROID_RELEASE_BUILD));
    }

    #[test]
    fn android_and_desktop_pull_logs_enforce_guards_and_write_files() {
        let dir = std::env::temp_dir().join(format!("mistel-lab-pull-logs-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let out_dir = dir.join("pulled");
        let runner = Arc::new(FakeRunner::new(vec![
            (
                vec!["devices", "-l"],
                CommandOutput {
                    ok: true,
                    stdout: b"List of devices attached\nTESTSER device model:Test\n".to_vec(),
                    stderr: String::new(),
                },
            ),
            (
                vec!["getprop"],
                CommandOutput {
                    ok: true,
                    stdout: b"pkg=dev.nxnative.android.peanuts\npkgFlags=[ HAS_CODE ]\n\
                              pkg=dev.nxnative.android.test.peanuts\npkgFlags=[ DEBUGGABLE ]\n"
                        .to_vec(),
                    stderr: String::new(),
                },
            ),
            (
                vec!["logcat", "-d"],
                CommandOutput { ok: true, stdout: b"I/nxnative: hello logcat\n".to_vec(), stderr: String::new() },
            ),
            (
                vec!["exec-out", "run-as"],
                CommandOutput {
                    ok: true,
                    stdout: b"files/peanuts.log\nfiles/logs/0100000000ABC000.log\n".to_vec(),
                    stderr: String::new(),
                },
            ),
            (
                vec!["run-as", "files/logs/0100000000ABC000.log"],
                CommandOutput { ok: true, stdout: b"[boot] stage 1 ok\n".to_vec(), stderr: String::new() },
            ),
            (
                vec!["run-as", "files/peanuts.log"],
                CommandOutput { ok: true, stdout: b"[peanuts] ready\n".to_vec(), stderr: String::new() },
            ),
        ]));
        let mut reg = LabRegistry::new();
        reg.register(Box::new(AndroidAdbBackend::with_runner(
            Some(PathBuf::from("adb")),
            Arc::clone(&runner) as Arc<dyn CommandRunner>,
        )));

        let err =
            reg.pull_logs("android-adb:TESTSER:dev.nxnative.android.peanuts", None, &out_dir, 500, false).unwrap_err();
        assert!(err.to_string().contains(ANDROID_RELEASE_BUILD));

        let dry = reg
            .pull_logs(
                "android-adb:TESTSER:dev.nxnative.android.test.peanuts",
                Some("0100000000abc000"),
                &out_dir,
                500,
                true,
            )
            .unwrap();
        assert!(dry.ok && dry.dry_run && dry.planned_commands.len() >= 2);
        assert!(!out_dir.exists());

        let live = reg
            .pull_logs(
                "android-adb:TESTSER:dev.nxnative.android.test.peanuts",
                Some("0100000000abc000"),
                &out_dir,
                500,
                false,
            )
            .unwrap();
        assert!(live.ok);
        assert!(live.logcat_path.is_some());
        assert!(live.game_log_path.is_some());
        assert_eq!(live.files.len(), 3);
        assert!(out_dir.join("logcat.txt").is_file());
        assert!(out_dir.join("peanuts.log").is_file());
        assert!(out_dir.join("0100000000ABC000.log").is_file());

        let sandbox = dir.join("sandbox");
        let logs = sandbox.join("logs");
        std::fs::create_dir_all(&logs).unwrap();
        std::fs::write(logs.join("run.log"), b"sandbox run\n").unwrap();
        let exe = dir.join("pc.bin");
        std::fs::write(&exe, b"bin").unwrap();
        let mut dreg = LabRegistry::new();
        dreg.register(Box::new(DesktopLocalBackend::with_runner(
            vec![DesktopTargetSpec {
                id: "pc-test".to_string(),
                label: "PC".to_string(),
                executable: exe,
                save_sandbox_dir: sandbox,
                arch: "x86_64".to_string(),
                test_only: true,
            }],
            Arc::clone(&runner) as Arc<dyn CommandRunner>,
        )));
        let desk_out = dir.join("desk-out");
        let desk_rep = dreg.pull_logs("desktop-local:pc-test", None, &desk_out, 100, false).unwrap();
        assert!(desk_rep.ok);
        assert_eq!(desk_rep.files.len(), 1);
        assert!(desk_out.join("run.log").is_file());

        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn pipe_collector_does_not_hang_when_grandchild_holds_pipe_open() {
        struct StuckPipe {
            first: &'static [u8],
            sent: bool,
            release: std::sync::mpsc::Receiver<()>,
        }

        impl Read for StuckPipe {
            fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
                if !self.sent {
                    self.sent = true;
                    let n = self.first.len().min(buf.len());
                    buf[..n].copy_from_slice(&self.first[..n]);
                    return Ok(n);
                }
                let _ = self.release.recv();
                Ok(0)
            }
        }

        let (tx_out, rx_out) = std::sync::mpsc::channel();
        let (tx_err, rx_err) = std::sync::mpsc::channel();
        let out =
            PipeCollector::spawn(StuckPipe { first: b"List of devices attached\n", sent: false, release: rx_out });
        let err = PipeCollector::spawn(StuckPipe { first: b"", sent: false, release: rx_err });

        let start = Instant::now();
        let (stdout, stderr) = drain_pipes(out, err, Duration::from_millis(50));
        assert!(start.elapsed() < Duration::from_secs(1));
        assert_eq!(stdout, b"List of devices attached\n");
        assert!(stderr.is_empty());
        drop(tx_out);
        drop(tx_err);
    }
}
