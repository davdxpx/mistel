//! Zero-install managed toolchain provisioning for Mistel Studio (`toolchain.rs`).
//!
//! Downloads `micromamba` (official GitHub release) into `<data_dir>/toolchain/`, creates an
//! isolated `conda-forge` environment (`python=3.14`, `spirv-tools`, `dotnet-runtime>=10,<11`,
//! `fonttools`, `pip`, `git`, `cmake`, `ninja`, and MinGW-w64 UCRT GCC on Windows or C compiler +
//! zlib on Unix), installs Python packer packages (`capstone`, `lz4`, `zbic`), builds static zlib
//! on Windows + `nximport_cli`, connects the target engine repository (`peanuts`), and stores the
//! resolved paths into `recomp-env.toml`.

use std::collections::HashSet;
use std::fs;
use std::io::{BufRead, BufReader};
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

use mistel_core::recomp::{
    find_cmake_bin, find_gcc_bin, find_git_bin, load_recomp_env, recomp_build_importer,
    recomp_connect_engine, recomp_doctor, resolve_importer_src_dir, resolve_python,
    save_recomp_env, ConnectEngineOptions, RecompBuildImporterOptions, RecompEnvConfig,
    SystemRecompRunner, DEFAULT_ENGINE_ID,
};
use mncf::zip::Archive;
use serde::Serialize;

pub const MICROMAMBA_URL_WIN_64: &str =
    "https://github.com/mamba-org/micromamba-releases/releases/latest/download/micromamba-win-64";
pub const MICROMAMBA_URL_LINUX_64: &str =
    "https://github.com/mamba-org/micromamba-releases/releases/latest/download/micromamba-linux-64";
pub const MICROMAMBA_URL_MAC_ARM64: &str =
    "https://github.com/mamba-org/micromamba-releases/releases/latest/download/micromamba-osx-arm64";
pub const MICROMAMBA_URL_MAC_X64: &str =
    "https://github.com/mamba-org/micromamba-releases/releases/latest/download/micromamba-osx-64";
pub const ZLIB_ZIP_URL: &str =
    "https://github.com/madler/zlib/releases/download/v1.3.1/zlib131.zip";

const MAX_MICROMAMBA_BYTES: usize = 64 * 1024 * 1024;
const MAX_ZLIB_ZIP_BYTES: usize = 16 * 1024 * 1024;
const MAX_ZLIB_UNPACKED_BYTES: usize = 32 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolchainProgress {
    pub stage: String,
    pub step: u8,
    pub total_steps: u8,
    pub message: String,
    pub done_bytes: u64,
    pub total_bytes: Option<u64>,
    pub log_line: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolchainStatus {
    pub ready: bool,
    pub micromamba_installed: bool,
    pub env_installed: bool,
    pub git_path: Option<String>,
    pub python_path: Option<String>,
    pub cmake_path: Option<String>,
    pub gcc_path: Option<String>,
    pub importer_path: Option<String>,
    pub engine_connected: bool,
    pub keys_configured: bool,
    pub toolchain_dir: String,
    pub work_root: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolchainInstallResult {
    pub ok: bool,
    pub status: ToolchainStatus,
    pub warnings: Vec<String>,
}

/// Guards against concurrent managed toolchain installations and coordinates cancellation.
#[derive(Default)]
pub struct ToolchainInstallControl {
    active: AtomicBool,
    cancel: Arc<AtomicBool>,
}

pub struct ToolchainInstallGuard<'a> {
    control: &'a ToolchainInstallControl,
}

impl Drop for ToolchainInstallGuard<'_> {
    fn drop(&mut self) {
        self.control.cancel.store(false, Ordering::SeqCst);
        self.control.active.store(false, Ordering::SeqCst);
    }
}

impl ToolchainInstallControl {
    pub fn begin(&self) -> Result<(ToolchainInstallGuard<'_>, Arc<AtomicBool>), String> {
        if self.active.swap(true, Ordering::SeqCst) {
            return Err("Build tools setup is already running".into());
        }
        self.cancel.store(false, Ordering::SeqCst);
        Ok((ToolchainInstallGuard { control: self }, self.cancel.clone()))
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

pub fn micromamba_url(os: &str, arch: &str) -> Result<&'static str, String> {
    match (os, arch) {
        ("windows", "x86_64") => Ok(MICROMAMBA_URL_WIN_64),
        ("linux", "x86_64") => Ok(MICROMAMBA_URL_LINUX_64),
        ("macos", "aarch64") => Ok(MICROMAMBA_URL_MAC_ARM64),
        ("macos", "x86_64") => Ok(MICROMAMBA_URL_MAC_X64),
        _ => Err(format!(
            "Automatic toolchain download is not available for {os}/{arch}; configure tools manually in Settings."
        )),
    }
}

pub fn toolchain_root(data_dir: &Path) -> PathBuf {
    data_dir.join("toolchain")
}

pub fn micromamba_exe_path(tc_root: &Path) -> PathBuf {
    tc_root.join(if cfg!(windows) {
        "micromamba.exe"
    } else {
        "micromamba"
    })
}

pub fn managed_env_dir(tc_root: &Path) -> PathBuf {
    tc_root.join("env")
}

pub fn managed_bin_dir(tc_root: &Path) -> PathBuf {
    tc_root.join("bin")
}

pub fn managed_zlib_dir(tc_root: &Path) -> PathBuf {
    tc_root.join("zlib")
}

pub fn default_work_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("work")
}

fn check_cancelled(cancel: &AtomicBool) -> Result<(), String> {
    if cancel.load(Ordering::Relaxed) {
        Err("Build tools installation was cancelled.".into())
    } else {
        Ok(())
    }
}

fn effective_cfg_for_inspect(config_dir: &Path, data_dir: &Path) -> RecompEnvConfig {
    let mut cfg = load_recomp_env(config_dir).unwrap_or_default();
    let tc_root = toolchain_root(data_dir);
    if cfg
        .toolchain_dir
        .as_deref()
        .is_none_or(|s| s.trim().is_empty())
        && tc_root.is_dir()
    {
        cfg.toolchain_dir = Some(tc_root.display().to_string());
    }
    cfg
}

/// Inspects managed + configured build tools, engine connection, and keys without running external builds.
pub fn inspect_status(config_dir: &Path, data_dir: &Path) -> ToolchainStatus {
    let tc_root = toolchain_root(data_dir);
    let cfg = effective_cfg_for_inspect(config_dir, data_dir);
    let doc = recomp_doctor(&cfg);

    let micromamba_installed = micromamba_exe_path(&tc_root).is_file();
    let git_path = find_git_bin(&cfg).map(|p| p.display().to_string());
    let python_path = resolve_python(&cfg).map(|p| p.display().to_string());
    let cmake_path = find_cmake_bin(&cfg).map(|p| p.display().to_string());
    let gcc_path = find_gcc_bin(&cfg).map(|p| p.display().to_string());

    let find_item = |id: &str| {
        doc.items
            .iter()
            .find(|i| i.id == id)
            .filter(|i| i.ok)
            .and_then(|i| i.resolved_path.clone())
    };
    let importer_path = find_item("nximport_cli");
    let engine_connected = doc.items.iter().any(|i| i.id == "peanuts_repo" && i.ok);
    let keys_configured = doc.items.iter().any(|i| i.id == "prod_keys" && i.ok);
    let env_installed =
        python_path.is_some() && git_path.is_some() && cmake_path.is_some() && gcc_path.is_some();
    let ready = env_installed && importer_path.is_some() && engine_connected;

    ToolchainStatus {
        ready,
        micromamba_installed,
        env_installed,
        git_path,
        python_path,
        cmake_path,
        gcc_path,
        importer_path,
        engine_connected,
        keys_configured,
        toolchain_dir: tc_root.display().to_string(),
        work_root: cfg
            .work_root
            .unwrap_or_else(|| default_work_dir(data_dir).display().to_string()),
    }
}

#[cfg(unix)]
fn mark_executable(path: &Path) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(0o755))
        .map_err(|e| format!("could not mark {} executable: {e}", path.display()))
}

#[cfg(not(unix))]
fn mark_executable(_path: &Path) -> Result<(), String> {
    Ok(())
}

struct StepInfo<'a> {
    stage: &'a str,
    step: u8,
    message: &'a str,
}

async fn download_https_bytes(
    url: &str,
    max_bytes: usize,
    info: StepInfo<'_>,
    cancel: &AtomicBool,
    on_progress: &(dyn Fn(ToolchainProgress) + Send + Sync),
) -> Result<Vec<u8>, String> {
    if !url.starts_with("https://") {
        return Err(format!("Refusing insecure download URL: {url}"));
    }
    if rustls::crypto::CryptoProvider::get_default().is_none() {
        #[allow(deprecated)]
        let _ = rustls::crypto::ring::default_provider().install_default();
    }
    let client = reqwest::Client::builder()
        .https_only(true)
        .timeout(Duration::from_secs(300))
        .build()
        .map_err(|e| format!("Could not initialize HTTPS client: {e}"))?;

    let mut resp = client
        .get(url)
        .header("User-Agent", "mistel-studio")
        .send()
        .await
        .map_err(|e| format!("Download failed ({url}): {e}"))?;
    if !resp.status().is_success() {
        return Err(format!(
            "Download failed with HTTP {} ({url})",
            resp.status()
        ));
    }

    let total_bytes = resp.content_length();
    if let Some(len) = total_bytes {
        if len > max_bytes as u64 {
            return Err(format!(
                "Download size ({len} bytes) exceeds limit ({max_bytes} bytes)."
            ));
        }
    }

    let mut buf = Vec::with_capacity(
        total_bytes
            .and_then(|n| usize::try_from(n).ok())
            .unwrap_or(0)
            .min(max_bytes),
    );
    let mut last_emit = Instant::now() - Duration::from_secs(1);
    on_progress(ToolchainProgress {
        stage: info.stage.into(),
        step: info.step,
        total_steps: 5,
        message: info.message.into(),
        done_bytes: 0,
        total_bytes,
        log_line: None,
    });

    while let Some(chunk) = resp
        .chunk()
        .await
        .map_err(|e| format!("Download interrupted: {e}"))?
    {
        check_cancelled(cancel)?;
        if buf.len() + chunk.len() > max_bytes {
            return Err(format!("Download exceeded {max_bytes} bytes."));
        }
        buf.extend_from_slice(&chunk);
        if last_emit.elapsed() >= Duration::from_millis(80) {
            on_progress(ToolchainProgress {
                stage: info.stage.into(),
                step: info.step,
                total_steps: 5,
                message: info.message.into(),
                done_bytes: buf.len() as u64,
                total_bytes,
                log_line: None,
            });
            last_emit = Instant::now();
        }
    }

    on_progress(ToolchainProgress {
        stage: info.stage.into(),
        step: info.step,
        total_steps: 5,
        message: info.message.into(),
        done_bytes: buf.len() as u64,
        total_bytes: total_bytes.or(Some(buf.len() as u64)),
        log_line: None,
    });
    Ok(buf)
}

fn safe_rel_zip_path(name: &str) -> Result<PathBuf, String> {
    if name.is_empty()
        || name.starts_with('/')
        || name.contains('\\')
        || name.contains('\0')
        || name.contains(':')
    {
        return Err(format!("Unsafe archive entry path: {name:?}"));
    }
    let mut out = PathBuf::new();
    for part in name.split('/') {
        if part.is_empty() || part == "." || part == ".." {
            return Err(format!("Unsafe archive path segment: {name:?}"));
        }
        out.push(part);
    }
    if !out.components().all(|c| matches!(c, Component::Normal(_))) || out.as_os_str().is_empty() {
        return Err(format!("Unsafe archive path: {name:?}"));
    }
    Ok(out)
}

fn extract_zip_safe(zip_bytes: &[u8], dest_dir: &Path, max_unpacked: usize) -> Result<(), String> {
    let archive = Archive::open(zip_bytes).map_err(|e| format!("Invalid ZIP archive: {}", e.0))?;
    let mut budget = max_unpacked;
    let mut seen = HashSet::new();
    for entry in &archive.entries {
        if entry.name.ends_with('/') {
            continue;
        }
        let rel = safe_rel_zip_path(&entry.name)?;
        if !seen.insert(rel.clone()) {
            continue;
        }
        if !entry.readable() {
            return Err(format!("Unsupported ZIP compression on {}", entry.name));
        }
        let data = archive
            .read(entry, budget.saturating_add(1))
            .map_err(|e| format!("Failed reading {} from archive: {}", entry.name, e.0))?;
        if data.len() > budget {
            return Err("Archive unpacked size exceeded safety limit.".into());
        }
        budget -= data.len();
        let target = dest_dir.join(&rel);
        if let Some(p) = target.parent() {
            fs::create_dir_all(p).map_err(|e| format!("Failed creating {}: {e}", p.display()))?;
        }
        fs::write(&target, &data)
            .map_err(|e| format!("Failed writing {}: {e}", target.display()))?;
    }
    Ok(())
}

fn run_streaming(
    program: &Path,
    args: &[String],
    cwd: Option<&Path>,
    envs: &[(&str, &str)],
    info: StepInfo<'_>,
    cancel: &AtomicBool,
    on_progress: &(dyn Fn(ToolchainProgress) + Send + Sync),
) -> Result<Vec<String>, String> {
    check_cancelled(cancel)?;
    let mut cmd = Command::new(program);
    cmd.args(args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .env("PYTHONUTF8", "1")
        .env("PYTHONIOENCODING", "utf-8")
        .env("PYTHONUNBUFFERED", "1");
    if let Some(dir) = cwd {
        cmd.current_dir(dir);
    }
    for &(k, v) in envs {
        cmd.env(k, v);
    }

    let mut child = cmd
        .spawn()
        .map_err(|e| format!("Failed starting {}: {e}", program.display()))?;
    let (tx, rx) = mpsc::channel::<String>();

    if let Some(stdout) = child.stdout.take() {
        let tx_out = tx.clone();
        std::thread::spawn(move || {
            let reader = BufReader::new(stdout);
            for line in reader.lines().map_while(Result::ok) {
                let _ = tx_out.send(line);
            }
        });
    }
    if let Some(stderr) = child.stderr.take() {
        let tx_err = tx.clone();
        std::thread::spawn(move || {
            let reader = BufReader::new(stderr);
            for line in reader.lines().map_while(Result::ok) {
                let _ = tx_err.send(line);
            }
        });
    }
    drop(tx);

    let mut tail = Vec::new();
    loop {
        if cancel.load(Ordering::Relaxed) {
            let _ = child.kill();
            let _ = child.wait();
            return Err("Build tools installation was cancelled.".into());
        }
        match rx.recv_timeout(Duration::from_millis(120)) {
            Ok(line) => {
                let clean = line.trim().to_string();
                if !clean.is_empty() {
                    tail.push(clean.clone());
                    if tail.len() > 60 {
                        tail.remove(0);
                    }
                    on_progress(ToolchainProgress {
                        stage: info.stage.into(),
                        step: info.step,
                        total_steps: 5,
                        message: info.message.into(),
                        done_bytes: 0,
                        total_bytes: None,
                        log_line: Some(clean),
                    });
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => continue,
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }

    let status = child
        .wait()
        .map_err(|e| format!("Failed waiting for {}: {e}", program.display()))?;
    if !status.success() {
        return Err(format!(
            "{} exited with {}: {}",
            program.display(),
            status.code().unwrap_or(1),
            tail.iter()
                .rev()
                .take(6)
                .cloned()
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .collect::<Vec<_>>()
                .join(" | ")
        ));
    }
    Ok(tail)
}

fn ensure_static_zlib_windows(
    tc_root: &Path,
    env_dir: &Path,
    zlib_zip: Vec<u8>,
    cancel: &AtomicBool,
    on_progress: &(dyn Fn(ToolchainProgress) + Send + Sync),
) -> Result<(), String> {
    let zlib_dir = managed_zlib_dir(tc_root);
    let out_lib = zlib_dir.join("lib").join("libzlibstatic.a");
    let out_inc = zlib_dir.join("include");
    if out_lib.is_file() && out_inc.join("zlib.h").is_file() && out_inc.join("zconf.h").is_file() {
        return Ok(());
    }

    let tmp_src = tc_root.join("tmp-zlib-src");
    let tmp_bld = tc_root.join("tmp-zlib-build");
    let _ = fs::remove_dir_all(&tmp_src);
    let _ = fs::remove_dir_all(&tmp_bld);
    fs::create_dir_all(&tmp_src)
        .map_err(|e| format!("Could not create {}: {e}", tmp_src.display()))?;
    extract_zip_safe(&zlib_zip, &tmp_src, MAX_ZLIB_UNPACKED_BYTES)?;

    let src_inner = fs::read_dir(&tmp_src)
        .map_err(|e| e.to_string())?
        .flatten()
        .map(|e| e.path())
        .find(|p| p.is_dir() && p.join("CMakeLists.txt").is_file())
        .ok_or_else(|| "zlib archive did not contain CMakeLists.txt".to_string())?;

    let lib_bin = env_dir.join("Library").join("bin");
    let cmake = lib_bin.join("cmake.exe");
    let ninja = lib_bin.join("ninja.exe");
    let gcc = lib_bin.join("x86_64-w64-mingw32-gcc.exe");
    if !cmake.is_file() || !ninja.is_file() || !gcc.is_file() {
        return Err("Managed CMake, Ninja, or GCC is missing after micromamba install.".into());
    }

    let mut path_dirs = vec![lib_bin.clone(), env_dir.to_path_buf()];
    if let Some(existing) = std::env::var_os("PATH") {
        path_dirs.extend(std::env::split_paths(&existing));
    }
    let path_env = std::env::join_paths(path_dirs)
        .map_err(|e| e.to_string())?
        .to_string_lossy()
        .into_owned();

    let norm = |p: &Path| p.display().to_string().replace('\\', "/");
    let cfg_args = vec![
        "-G".into(),
        "Ninja".into(),
        "-S".into(),
        norm(&src_inner),
        "-B".into(),
        norm(&tmp_bld),
        "-DCMAKE_BUILD_TYPE=Release".into(),
        format!("-DCMAKE_C_COMPILER={}", norm(&gcc)),
        format!("-DCMAKE_MAKE_PROGRAM={}", norm(&ninja)),
        "-DZLIB_BUILD_EXAMPLES=OFF".into(),
    ];
    run_streaming(
        &cmake,
        &cfg_args,
        None,
        &[("PATH", &path_env)],
        StepInfo {
            stage: "zlib",
            step: 3,
            message: "Configuring static zlib helper",
        },
        cancel,
        on_progress,
    )?;

    let bld_args = vec![
        "--build".into(),
        norm(&tmp_bld),
        "--target".into(),
        "zlibstatic".into(),
        "--parallel".into(),
    ];
    run_streaming(
        &cmake,
        &bld_args,
        None,
        &[("PATH", &path_env)],
        StepInfo {
            stage: "zlib",
            step: 3,
            message: "Building static zlib archive",
        },
        cancel,
        on_progress,
    )?;

    let built_lib = tmp_bld.join("libzlibstatic.a");
    let built_zconf = tmp_bld.join("zconf.h");
    let src_zlib = src_inner.join("zlib.h");
    if !built_lib.is_file() || !built_zconf.is_file() || !src_zlib.is_file() {
        return Err("Static zlib build finished without expected output files.".into());
    }

    fs::create_dir_all(out_lib.parent().unwrap()).map_err(|e| e.to_string())?;
    fs::create_dir_all(&out_inc).map_err(|e| e.to_string())?;
    fs::copy(&built_lib, &out_lib).map_err(|e| format!("Failed copying libzlibstatic.a: {e}"))?;
    fs::copy(&src_zlib, out_inc.join("zlib.h"))
        .map_err(|e| format!("Failed copying zlib.h: {e}"))?;
    fs::copy(&built_zconf, out_inc.join("zconf.h"))
        .map_err(|e| format!("Failed copying zconf.h: {e}"))?;

    let _ = fs::remove_dir_all(&tmp_src);
    let _ = fs::remove_dir_all(&tmp_bld);
    Ok(())
}

/// Runs the full zero-install setup flow into `<data_dir>/toolchain` and `<data_dir>/engines`.
pub async fn install_toolchain(
    config_dir: PathBuf,
    data_dir: PathBuf,
    engine_id: Option<String>,
    cancel: Arc<AtomicBool>,
    on_progress: Arc<dyn Fn(ToolchainProgress) + Send + Sync>,
) -> Result<ToolchainInstallResult, String> {
    check_cancelled(&cancel)?;
    let tc_root = toolchain_root(&data_dir);
    let mm_exe = micromamba_exe_path(&tc_root);
    fs::create_dir_all(&tc_root)
        .map_err(|e| format!("Could not create {}: {e}", tc_root.display()))?;

    // Stage 1: micromamba bootstrap binary
    if !mm_exe.is_file() {
        let url = micromamba_url(std::env::consts::OS, std::env::consts::ARCH)?;
        let bytes = download_https_bytes(
            url,
            MAX_MICROMAMBA_BYTES,
            StepInfo {
                stage: "micromamba",
                step: 1,
                message: "Downloading isolated package manager (micromamba)",
            },
            &cancel,
            on_progress.as_ref(),
        )
        .await?;
        let part = tc_root.join(format!("micromamba.part-{}", std::process::id()));
        fs::write(&part, &bytes).map_err(|e| format!("Could not write micromamba binary: {e}"))?;
        mark_executable(&part)?;
        if mm_exe.exists() {
            let _ = fs::remove_file(&mm_exe);
        }
        fs::rename(&part, &mm_exe)
            .map_err(|e| format!("Could not place micromamba binary: {e}"))?;
    } else {
        on_progress(ToolchainProgress {
            stage: "micromamba".into(),
            step: 1,
            total_steps: 5,
            message: "Isolated package manager ready".into(),
            done_bytes: 0,
            total_bytes: None,
            log_line: None,
        });
    }

    // Download zlib source archive on Windows upfront if not built yet, so the blocking phase needs no HTTPS client.
    let need_static_zlib = cfg!(windows)
        && !managed_zlib_dir(&tc_root)
            .join("lib")
            .join("libzlibstatic.a")
            .is_file();
    let zlib_bytes = if need_static_zlib {
        Some(
            download_https_bytes(
                ZLIB_ZIP_URL,
                MAX_ZLIB_ZIP_BYTES,
                StepInfo {
                    stage: "zlib",
                    step: 3,
                    message: "Downloading portable zlib source for importer build",
                },
                &cancel,
                on_progress.as_ref(),
            )
            .await?,
        )
    } else {
        None
    };

    tokio::task::spawn_blocking(move || {
        install_toolchain_blocking(
            &config_dir,
            &data_dir,
            engine_id.as_deref().unwrap_or(DEFAULT_ENGINE_ID),
            zlib_bytes,
            &cancel,
            on_progress.as_ref(),
        )
    })
    .await
    .map_err(|e| format!("Toolchain setup worker panicked: {e}"))?
}

/// Blocking wrapper around [`install_toolchain`] for non-Tokio UI worker threads.
pub fn run_install_toolchain_blocking(
    config_dir: PathBuf,
    data_dir: PathBuf,
    engine_id: Option<String>,
    cancel: Arc<AtomicBool>,
    on_progress: Arc<dyn Fn(ToolchainProgress) + Send + Sync>,
) -> Result<ToolchainInstallResult, String> {
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .map_err(|e| format!("Could not start async runtime: {e}"))?;
    rt.block_on(install_toolchain(
        config_dir,
        data_dir,
        engine_id,
        cancel,
        on_progress,
    ))
}

fn install_toolchain_blocking(
    config_dir: &Path,
    data_dir: &Path,
    engine_id: &str,
    zlib_bytes: Option<Vec<u8>>,
    cancel: &AtomicBool,
    on_progress: &(dyn Fn(ToolchainProgress) + Send + Sync),
) -> Result<ToolchainInstallResult, String> {
    let tc_root = toolchain_root(data_dir);
    let mm_exe = micromamba_exe_path(&tc_root);
    let env_dir = managed_env_dir(&tc_root);
    let bin_dir = managed_bin_dir(&tc_root);
    let mamba_root = tc_root.join("mamba");
    let pip_cache = mamba_root.join("pip");
    let engines_dir = data_dir.join("engines");
    fs::create_dir_all(&bin_dir).map_err(|e| e.to_string())?;
    fs::create_dir_all(&mamba_root).map_err(|e| e.to_string())?;

    // Stage 2: Create conda-forge environment + pip packer deps
    let mut cfg = load_recomp_env(config_dir).map_err(|e| e.to_string())?;
    cfg.toolchain_dir = Some(tc_root.display().to_string());

    let have_core_bins = resolve_python(&cfg).is_some()
        && find_git_bin(&cfg).is_some()
        && find_cmake_bin(&cfg).is_some()
        && find_gcc_bin(&cfg).is_some();

    if !have_core_bins {
        let mut specs = vec![
            "python=3.14",
            "spirv-tools",
            "dotnet-runtime>=10,<11",
            "fonttools",
            "pip",
            "git",
            "cmake>=3.22",
            "ninja",
        ];
        if cfg!(windows) {
            specs.push("m2w64-gcc>=13");
        } else {
            specs.push("c-compiler");
            specs.push("zlib");
        }
        let mut args = vec![
            "create".to_string(),
            "-y".to_string(),
            "-p".to_string(),
            env_dir.display().to_string(),
            "-c".to_string(),
            "conda-forge".to_string(),
            "--override-channels".to_string(),
        ];
        for s in specs {
            args.push(s.to_string());
        }
        let mamba_str = mamba_root.display().to_string();
        let pip_str = pip_cache.display().to_string();
        run_streaming(
            &mm_exe,
            &args,
            None,
            &[
                ("MAMBA_ROOT_PREFIX", &mamba_str),
                ("PIP_CACHE_DIR", &pip_str),
            ],
            StepInfo {
                stage: "env",
                step: 2,
                message: "Installing isolated Python, Git, CMake, and compiler",
            },
            cancel,
            on_progress,
        )?;
    }

    let py_exe = if cfg!(windows) {
        env_dir.join("python.exe")
    } else {
        env_dir.join("bin").join("python3")
    };
    if !py_exe.is_file() {
        return Err(format!(
            "Managed Python executable missing at {}",
            py_exe.display()
        ));
    }

    let pip_args = vec![
        "-m".into(),
        "pip".into(),
        "install".into(),
        "--disable-pip-version-check".into(),
        "--no-warn-script-location".into(),
        "capstone>=5,<6".into(),
        "lz4".into(),
        "zbic==1.0.1.post1".into(),
    ];
    let pip_str = pip_cache.display().to_string();
    run_streaming(
        &py_exe,
        &pip_args,
        None,
        &[("PIP_CACHE_DIR", &pip_str)],
        StepInfo {
            stage: "pip",
            step: 2,
            message: "Installing Python packer packages (capstone, lz4, zbic)",
        },
        cancel,
        on_progress,
    )?;

    cfg.python = Some(py_exe.display().to_string());
    if cfg.work_root.as_deref().is_none_or(|s| s.trim().is_empty()) {
        cfg.work_root = Some(default_work_dir(data_dir).display().to_string());
    }
    cfg = save_recomp_env(config_dir, &cfg).map_err(|e| e.to_string())?;

    // Stage 3: Build static zlib on Windows & connect target engine repo
    if let Some(zbytes) = zlib_bytes {
        on_progress(ToolchainProgress {
            stage: "zlib".into(),
            step: 3,
            total_steps: 5,
            message: "Building static zlib helper".into(),
            done_bytes: 0,
            total_bytes: None,
            log_line: None,
        });
        ensure_static_zlib_windows(&tc_root, &env_dir, zbytes, cancel, on_progress)?;
    }

    check_cancelled(cancel)?;
    on_progress(ToolchainProgress {
        stage: "engine".into(),
        step: 3,
        total_steps: 5,
        message: format!("Connecting {engine_id} repository"),
        done_bytes: 0,
        total_bytes: None,
        log_line: None,
    });

    let mut warnings = Vec::new();
    let existing_engine_dir = cfg
        .engines
        .get(engine_id)
        .map(PathBuf::from)
        .filter(|p| p.is_dir());
    let connect_res = match existing_engine_dir {
        Some(dir) if !dir.join(".git").exists() => Ok(None),
        _ => recomp_connect_engine(
            config_dir,
            &engines_dir,
            &ConnectEngineOptions {
                engine_id: engine_id.to_string(),
                local_path: None,
                repo_url: None,
                branch: None,
                target_dir: None,
                set_active: true,
                dry_run: false,
            },
            &SystemRecompRunner,
        )
        .map(Some),
    };
    if let Err(e) = connect_res {
        return Err(e.to_string());
    }

    // Stage 4: Build nximport_cli into <toolchain_dir>/bin
    check_cancelled(cancel)?;
    cfg = load_recomp_env(config_dir).map_err(|e| e.to_string())?;
    let active_repo = cfg
        .engines
        .get(engine_id)
        .or(cfg.peanuts_repo.as_ref())
        .map(PathBuf::from);
    let build_out = tc_root.join("build-nximport");
    let exe_name = if cfg!(windows) {
        "nximport_cli.exe"
    } else {
        "nximport_cli"
    };
    let installed_importer = bin_dir.join(exe_name);

    if active_repo
        .as_deref()
        .and_then(resolve_importer_src_dir)
        .is_some()
    {
        on_progress(ToolchainProgress {
            stage: "importer".into(),
            step: 4,
            total_steps: 5,
            message: "Compiling nximport_cli game importer".into(),
            done_bytes: 0,
            total_bytes: None,
            log_line: None,
        });
        let rep = recomp_build_importer(
            &cfg,
            &RecompBuildImporterOptions {
                build_dir: Some(build_out),
                dry_run: false,
            },
            &SystemRecompRunner,
        )
        .map_err(|e| e.to_string())?;
        warnings.extend(rep.warnings);
        if let Some(built) = rep.binary_path {
            let built_pb = PathBuf::from(&built);
            if built_pb.is_file() {
                fs::copy(&built_pb, &installed_importer).map_err(|e| {
                    format!("Failed installing {}: {e}", installed_importer.display())
                })?;
                mark_executable(&installed_importer)?;
                cfg.nximport_cli = Some(installed_importer.display().to_string());
            }
        }
    } else {
        warnings.push(
            "Connected engine has no importer CMake project (engine/peanuts/import or dm/peanuts/import); skipped nximport_cli build."
                .into(),
        );
    }

    // Stage 5: Save configuration & verify final status
    on_progress(ToolchainProgress {
        stage: "save".into(),
        step: 5,
        total_steps: 5,
        message: "Saving configuration".into(),
        done_bytes: 0,
        total_bytes: None,
        log_line: None,
    });
    cfg.toolchain_dir = Some(tc_root.display().to_string());
    save_recomp_env(config_dir, &cfg).map_err(|e| e.to_string())?;

    let status = inspect_status(config_dir, data_dir);
    Ok(ToolchainInstallResult {
        ok: status.env_installed && status.engine_connected,
        status,
        warnings,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn micromamba_url_maps_supported_platforms_and_rejects_unknown() {
        assert_eq!(
            micromamba_url("windows", "x86_64").unwrap(),
            MICROMAMBA_URL_WIN_64
        );
        assert_eq!(
            micromamba_url("linux", "x86_64").unwrap(),
            MICROMAMBA_URL_LINUX_64
        );
        assert_eq!(
            micromamba_url("macos", "aarch64").unwrap(),
            MICROMAMBA_URL_MAC_ARM64
        );
        assert_eq!(
            micromamba_url("macos", "x86_64").unwrap(),
            MICROMAMBA_URL_MAC_X64
        );
        assert!(micromamba_url("freebsd", "riscv64").is_err());
    }

    #[test]
    fn install_control_guards_concurrency_and_cancels() {
        let ctrl = ToolchainInstallControl::default();
        assert!(!ctrl.request_cancel());
        let (_guard, cancel) = ctrl.begin().unwrap();
        assert!(ctrl.begin().is_err());
        assert!(!cancel.load(Ordering::Relaxed));
        assert!(ctrl.request_cancel());
        assert!(cancel.load(Ordering::Relaxed));
        drop(_guard);
        assert!(!ctrl.request_cancel());
    }

    #[test]
    fn inspect_status_reads_managed_toolchain_layout() {
        let root = std::env::temp_dir().join(format!("mistel-tc-unit-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let cfg_dir = root.join("cfg");
        let data_dir = root.join("data");
        let tc = toolchain_root(&data_dir);
        fs::create_dir_all(tc.join("bin")).unwrap();
        fs::create_dir_all(tc.join("env").join("Library").join("bin")).unwrap();
        fs::create_dir_all(tc.join("env").join("bin")).unwrap();
        fs::create_dir_all(root.join("repo").join("dm").join("tools")).unwrap();
        fs::create_dir_all(root.join("repo").join("peanuts").join("scripts")).unwrap();
        fs::create_dir_all(root.join("repo").join("scripts")).unwrap();
        for f in [
            "dm/tools/insn_census.py",
            "dm/tools/nso_syms.py",
            "dm/tools/loader_census.py",
            "dm/tools/log_digest.py",
            "peanuts/scripts/peanuts_build.py",
            "scripts/pack_android.py",
        ] {
            fs::write(root.join("repo").join(f), b"").unwrap();
        }
        fs::write(micromamba_exe_path(&tc), b"mm").unwrap();
        if cfg!(windows) {
            fs::write(tc.join("env").join("python.exe"), b"").unwrap();
            fs::write(
                tc.join("env").join("Library").join("bin").join("git.exe"),
                b"",
            )
            .unwrap();
            fs::write(
                tc.join("env").join("Library").join("bin").join("cmake.exe"),
                b"",
            )
            .unwrap();
            fs::write(
                tc.join("env")
                    .join("Library")
                    .join("bin")
                    .join("x86_64-w64-mingw32-gcc.exe"),
                b"",
            )
            .unwrap();
            fs::write(tc.join("bin").join("nximport_cli.exe"), b"").unwrap();
        } else {
            fs::write(tc.join("env").join("bin").join("python3"), b"").unwrap();
            fs::write(tc.join("env").join("bin").join("git"), b"").unwrap();
            fs::write(tc.join("env").join("bin").join("cmake"), b"").unwrap();
            fs::write(tc.join("env").join("bin").join("gcc"), b"").unwrap();
            fs::write(tc.join("bin").join("nximport_cli"), b"").unwrap();
        }
        save_recomp_env(
            &cfg_dir,
            &RecompEnvConfig {
                active_engine: Some("peanuts".into()),
                peanuts_repo: Some(root.join("repo").display().to_string()),
                toolchain_dir: Some(tc.display().to_string()),
                ..Default::default()
            },
        )
        .unwrap();

        let st = inspect_status(&cfg_dir, &data_dir);
        assert!(st.micromamba_installed);
        assert!(st.env_installed);
        assert!(st.engine_connected);
        assert!(st.importer_path.is_some());
        assert!(st.ready);

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn resolve_importer_src_dir_accepts_restructured_and_legacy_layouts() {
        let root = std::env::temp_dir().join(format!("mistel-tc-layout-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);

        let restructured = root.join("restructured");
        fs::create_dir_all(restructured.join("engine/peanuts/import")).unwrap();
        fs::write(
            restructured.join("engine/peanuts/import/CMakeLists.txt"),
            b"",
        )
        .unwrap();
        assert_eq!(
            resolve_importer_src_dir(&restructured),
            Some(restructured.join("engine/peanuts/import"))
        );

        let legacy = root.join("legacy");
        fs::create_dir_all(legacy.join("dm/peanuts/import")).unwrap();
        fs::write(legacy.join("dm/peanuts/import/CMakeLists.txt"), b"").unwrap();
        assert_eq!(
            resolve_importer_src_dir(&legacy),
            Some(legacy.join("dm/peanuts/import"))
        );

        let _ = fs::remove_dir_all(&root);
    }
}
