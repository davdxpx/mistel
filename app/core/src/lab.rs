//! Pluggable lab execution backends for Android ADB test builds and local PC-native test targets.
//!
//! Keeps device/runtime discovery and push-target validation decoupled from Tauri so both `mistel-core` consumers
//! (desktop UI, `mistel-cli`, MCP server) enforce the same safety contracts:
//! - Android ADB: strict allowlist for debuggable `dev.nxnative.android.test.peanuts` and
//!   `dev.nxnative.android.peanutsdev`; unconditional refusal of release `dev.nxnative.android.peanuts`.
//! - Desktop local: configurable local test targets with isolated `DM_SAVE` sandbox directories.

use std::collections::BTreeMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};

/// Debuggable Peanuts Native test build package.
pub const ANDROID_TEST_BUILD: &str = "dev.nxnative.android.test.peanuts";
/// Debuggable Peanuts Native developer build package.
pub const ANDROID_DEV_BUILD: &str = "dev.nxnative.android.peanutsdev";
/// Release Peanuts Native package: unconditionally refused by Mistel automation and pushes.
pub const ANDROID_RELEASE_BUILD: &str = "dev.nxnative.android.peanuts";

/// Environment variable used by Peanuts Native and Mistel test runs to isolate saves.
pub const DM_SAVE_ENV: &str = "DM_SAVE";

const ADB_TIMEOUT: Duration = Duration::from_secs(5);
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
}

/// Aggregated discovery output across backends, including non-fatal diagnostics.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LabDiscoveryReport {
    pub targets: Vec<LabTarget>,
    pub diagnostics: Vec<String>,
}

/// Pluggable execution/target backend.
pub trait LabBackend: Send + Sync {
    fn kind(&self) -> TargetKind;
    fn name(&self) -> &'static str;
    fn discover(&self) -> (Vec<LabTarget>, Vec<String>);
    fn validate_push_target(&self, target_id: &str) -> Option<Result<TargetValidation>>;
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
        Err(Error::Value(
            "Mistel sends nothing to the release build of Peanuts Native (dev.nxnative.android.peanuts)".into(),
        ))
    } else {
        Err(Error::Value(format!("{package:?} is not an allowlisted Peanuts Native test or developer build")))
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
    fn run(&self, program: &Path, args: &[&str], timeout: Duration) -> std::result::Result<CommandOutput, String>;
}

/// Production command runner with bounded timeout and no console window on Windows.
#[derive(Debug, Default)]
pub struct SystemCommandRunner;

impl CommandRunner for SystemCommandRunner {
    fn run(&self, program: &Path, args: &[&str], timeout: Duration) -> std::result::Result<CommandOutput, String> {
        let mut cmd = Command::new(program);
        cmd.args(args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }
        let mut child = cmd.spawn().map_err(|e| format!("failed to start {}: {e}", program.display()))?;
        let mut out = child.stdout.take().expect("piped stdout");
        let mut err = child.stderr.take().expect("piped stderr");
        let out_handle = std::thread::spawn(move || {
            let mut buf = Vec::new();
            let _ = out.read_to_end(&mut buf);
            buf
        });
        let err_handle = std::thread::spawn(move || {
            let mut s = String::new();
            let _ = err.read_to_string(&mut s);
            s
        });
        let deadline = Instant::now() + timeout;
        let status = loop {
            match child.try_wait().map_err(|e| e.to_string())? {
                Some(status) => break status,
                None if Instant::now() >= deadline => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(format!("command timed out after {} s", timeout.as_secs()));
                }
                None => std::thread::sleep(Duration::from_millis(15)),
            }
        };
        Ok(CommandOutput {
            ok: status.success(),
            stdout: out_handle.join().unwrap_or_default(),
            stderr: err_handle.join().unwrap_or_default(),
        })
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

/// Android ADB lab backend enforcing the strict test/dev package allowlist and `DM_SAVE` isolation.
pub struct AndroidAdbBackend {
    adb_path: Option<PathBuf>,
    runner: Arc<dyn CommandRunner>,
}

impl AndroidAdbBackend {
    pub fn system() -> Self {
        Self { adb_path: find_adb(), runner: Arc::new(SystemCommandRunner) }
    }

    pub fn with_runner(adb_path: Option<PathBuf>, runner: Arc<dyn CommandRunner>) -> Self {
        Self { adb_path, runner }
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
        let out = match self.runner.run(adb, &["devices", "-l"], ADB_TIMEOUT) {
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

            let about = match self.runner.run(adb, &["-s", &dev.serial, "exec-out", ABOUT_CMD], ADB_TIMEOUT) {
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
            }));
        }
        None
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
#[derive(Debug, Default)]
pub struct DesktopLocalBackend {
    specs: Vec<DesktopTargetSpec>,
    diagnostics: Vec<String>,
}

impl DesktopLocalBackend {
    pub fn new(specs: Vec<DesktopTargetSpec>) -> Self {
        Self { specs, diagnostics: Vec::new() }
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
        Self { specs, diagnostics }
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
                }),
                Err(msg) => Err(Error::Value(msg)),
            });
        }
        if target_id.starts_with("desktop-local:") {
            return Some(Err(Error::Value(format!("desktop target {target_id:?} is not configured"))));
        }
        None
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
        let mut reg = Self::new();
        reg.register(Box::new(AndroidAdbBackend::system()));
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
}

#[cfg(test)]
mod tests {
    use super::*;

    struct FakeRunner {
        replies: Vec<(Vec<&'static str>, CommandOutput)>,
    }

    impl CommandRunner for FakeRunner {
        fn run(
            &self,
            _program: &Path,
            args: &[&str],
            _timeout: Duration,
        ) -> std::result::Result<CommandOutput, String> {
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
        let backend = AndroidAdbBackend::with_runner(None, Arc::new(FakeRunner { replies: Vec::new() }));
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

        let runner = Arc::new(FakeRunner {
            replies: vec![
                (
                    vec!["devices", "-l"],
                    CommandOutput { ok: true, stdout: devices_out.as_bytes().to_vec(), stderr: String::new() },
                ),
                (
                    vec!["exec-out"],
                    CommandOutput { ok: true, stdout: about_out.as_bytes().to_vec(), stderr: String::new() },
                ),
            ],
        });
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
}
