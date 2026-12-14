//! Recomp Workbench & Agent Rope (`recomp`): local Switch container ingest (`.nsp`/`.xci`/update/`.nup`
//! and local `prod.keys` + firmware), survey (`insn_census`, `nso_syms`, `loader_census`), pack (`peanuts_build.py`),
//! run log diagnosis (`log_digest.py`), and a deterministic 7-stage progress guide.
//!
//! Safety & isolation boundary:
//! - Keys (`prod.keys`, `title.keys`), firmware, and `.nsp`/`.xci`/`.nup` files remain strictly on the developer's machine.
//! - Nothing written here may touch a kit project's exportable tree, Git repository, or `.pnk` outputs.
//! - Key contents are never read, printed, or returned in reports.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

use mncf::write::{key as toml_key, string as toml_string};
use pnk::patches::{parse_patches, PatchSite};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::dump::{inspect_dump, DumpReport};
use crate::error::{io_error, read, write_atomic, Error, Result};
use crate::profile_edit::{load_and_check_patches, PatchesCheckReport};
use crate::project::load_project;

const ENV_FILE: &str = "recomp-env.toml";

/// Local-only toolchain configuration stored in Mistel's app config folder (`recomp-env.toml`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecompEnvConfig {
    #[serde(default)]
    pub active_engine: Option<String>,
    #[serde(default)]
    pub peanuts_repo: Option<String>,
    #[serde(default)]
    pub prod_keys: Option<String>,
    #[serde(default)]
    pub firmware: Option<String>,
    #[serde(default)]
    pub python: Option<String>,
    #[serde(default)]
    pub nximport_cli: Option<String>,
    #[serde(default)]
    pub work_root: Option<String>,
    #[serde(default)]
    pub toolchain_dir: Option<String>,
    #[serde(default)]
    pub engines: BTreeMap<String, String>,
}

pub const DEFAULT_ENGINE_ID: &str = "peanuts";
pub const PEANUTS_OFFICIAL_REPO: &str = "https://github.com/igawa6/peanuts-native.git";
pub const PEANUTS_DEFAULT_BRANCH: &str = "dev";

fn default_true() -> bool {
    true
}

/// Catalog metadata and local connection status for one recompilation target engine.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EngineDescriptor {
    pub id: String,
    pub name: String,
    pub format: String,
    pub status: String,
    pub summary: String,
    pub official_repo: Option<String>,
    pub default_branch: Option<String>,
    pub connected: bool,
    pub active: bool,
    pub local_path: Option<String>,
    pub managed_default_path: String,
}

/// Parameters for connecting an official or local target engine checkout.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConnectEngineOptions {
    pub engine_id: String,
    #[serde(default)]
    pub local_path: Option<PathBuf>,
    #[serde(default)]
    pub repo_url: Option<String>,
    #[serde(default)]
    pub branch: Option<String>,
    #[serde(default)]
    pub target_dir: Option<PathBuf>,
    #[serde(default = "default_true")]
    pub set_active: bool,
    #[serde(default)]
    pub dry_run: bool,
}

/// Result of connecting or updating a target engine checkout.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConnectEngineReport {
    pub ok: bool,
    pub engine_id: String,
    pub action: String,
    pub repo_path: String,
    pub repo_url: Option<String>,
    pub branch: Option<String>,
    pub active: bool,
    pub dry_run: bool,
    pub planned_commands: Vec<String>,
    pub log_tail: Vec<String>,
}

/// Output captured from one external tool invocation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CmdOutput {
    pub status: i32,
    pub stdout: String,
    pub stderr: String,
}

/// Abstraction over running `nximport_cli` and `peanuts-native` Python tools (real or fake in tests).
pub trait RecompRunner {
    fn run(&self, program: &Path, args: &[String], cwd: Option<&Path>, env: &[(&str, &str)]) -> Result<CmdOutput>;
}

/// Executes external tools on the local OS with UTF-8 unbuffered Python settings.
#[derive(Debug, Default, Clone, Copy)]
pub struct SystemRecompRunner;

impl RecompRunner for SystemRecompRunner {
    fn run(&self, program: &Path, args: &[String], cwd: Option<&Path>, env: &[(&str, &str)]) -> Result<CmdOutput> {
        let mut cmd = Command::new(program);
        cmd.args(args);
        if let Some(dir) = cwd {
            cmd.current_dir(dir);
        }
        cmd.env("PYTHONUTF8", "1");
        cmd.env("PYTHONIOENCODING", "utf-8");
        cmd.env("PYTHONUNBUFFERED", "1");
        for &(k, v) in env {
            cmd.env(k, v);
        }
        let out = cmd.output().map_err(|e| io_error(program, &e))?;
        Ok(CmdOutput {
            status: out.status.code().unwrap_or(1),
            stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
        })
    }
}

/// One resolved dependency in [`RecompDoctorReport`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DoctorCheckItem {
    pub id: String,
    pub ok: bool,
    pub required: bool,
    pub resolved_path: Option<String>,
    pub detail: String,
}

/// Health and readiness summary for local Switch recompilation work.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecompDoctorReport {
    pub ready_for_ingest: bool,
    pub ready_for_survey: bool,
    pub ready_for_pack: bool,
    pub ready_for_diagnose: bool,
    pub has_title_keys_beside: bool,
    pub items: Vec<DoctorCheckItem>,
    pub warnings: Vec<String>,
}

/// One title content entry returned by `nximport_cli probe` or `.nup` inspection.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProbedTitle {
    pub file_path: String,
    pub title_id: String,
    pub app_id: String,
    pub kind: String,
    pub version: u32,
    pub name: String,
    pub publisher: String,
}

/// Grouped view of one base title ID across base, update, and DLC inputs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProbedAppGroup {
    pub app_id: String,
    pub name: String,
    pub has_base: bool,
    pub latest_update_version: Option<u32>,
    pub dlc_count: usize,
    pub entries: Vec<ProbedTitle>,
}

/// Result of probing local `.nsp` / `.xci` / `.nup` files via `nximport_cli`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecompProbeReport {
    pub ok: bool,
    pub total_entries: usize,
    pub groups: Vec<ProbedAppGroup>,
    pub raw_output: String,
    pub warnings: Vec<String>,
}

/// Options for [`recomp_ingest`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecompIngestOptions {
    pub inputs: Vec<PathBuf>,
    pub out_dir: PathBuf,
    #[serde(default)]
    pub base_title_id: Option<String>,
    #[serde(default)]
    pub extract_firmware_fonts: bool,
    #[serde(default)]
    pub dry_run: bool,
}

/// Result of planning or running `.nsp`/`.xci` -> `.nup` + ExeFS (+ firmware fonts) ingest.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecompIngestReport {
    pub ok: bool,
    pub dry_run: bool,
    pub base_title_id: Option<String>,
    pub nup_path: String,
    pub exefs_dir: String,
    pub firmware_fonts_dir: Option<String>,
    pub extracted_modules: Vec<String>,
    pub main_build_id_16: Option<String>,
    pub dump_report: Option<DumpReport>,
    pub planned_commands: Vec<String>,
    pub notes: Vec<String>,
    pub warnings: Vec<String>,
}

/// Options for [`recomp_survey`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecompSurveyOptions {
    pub work_or_exefs_dir: PathBuf,
    #[serde(default)]
    pub reference_exefs_dir: Option<PathBuf>,
    #[serde(default)]
    pub dry_run: bool,
}

/// One structured action item discovered while surveying ExeFS modules.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SurveyChecklistItem {
    pub area: String,
    pub status: String,
    pub summary: String,
    pub next_hint: String,
}

/// Combined output of `insn_census.py`, `nso_syms.py`, and `loader_census.py`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecompSurveyReport {
    pub ok: bool,
    pub dry_run: bool,
    pub exefs_dir: String,
    pub summary_json_path: Option<String>,
    pub insn_counts: BTreeMap<String, u64>,
    pub syms_summary: Vec<String>,
    pub loader_summary: Vec<String>,
    #[serde(default)]
    pub profile_guess_lines: Vec<String>,
    pub checklist: Vec<SurveyChecklistItem>,
    pub planned_commands: Vec<String>,
    pub warnings: Vec<String>,
}

/// Options for [`recomp_build_importer`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecompBuildImporterOptions {
    #[serde(default)]
    pub build_dir: Option<PathBuf>,
    #[serde(default)]
    pub dry_run: bool,
}

/// Result of planning or building `nximport_cli` from `engine/peanuts/import` or `dm/peanuts/import`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecompBuildImporterReport {
    pub ok: bool,
    pub dry_run: bool,
    pub generator: Option<String>,
    pub build_dir: String,
    pub binary_path: Option<String>,
    pub planned_commands: Vec<String>,
    pub notes: Vec<String>,
    pub warnings: Vec<String>,
}

/// Options for [`recomp_port_update`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecompPortUpdateOptions {
    pub old_exefs_dir: PathBuf,
    pub new_exefs_dir: PathBuf,
    pub project_dir: PathBuf,
    #[serde(default)]
    pub version_label: Option<String>,
    #[serde(default)]
    pub dry_run: bool,
}

/// One fixed-offset patch site mapped from an old ExeFS `main` NSO to a new ExeFS `main` NSO.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PortedOffsetItem {
    pub id: String,
    pub kind: String,
    pub old_offset: u64,
    pub new_offset: Option<u64>,
    pub method: String,
    pub detail: String,
}

/// Result of porting `profile/patches.toml` across two Switch game ExeFS builds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecompPortUpdateReport {
    pub ok: bool,
    pub dry_run: bool,
    pub old_build_id_16: Option<String>,
    pub new_build_id_16: Option<String>,
    pub ported_items: Vec<PortedOffsetItem>,
    pub patches_after: PatchesCheckReport,
    pub build_toml_snippet: String,
    pub planned_commands: Vec<String>,
    pub warnings: Vec<String>,
}

/// Options for [`recomp_pack`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecompPackOptions {
    pub inputs: Vec<PathBuf>,
    #[serde(default)]
    pub nup_out: Option<PathBuf>,
    #[serde(default)]
    pub update_version: Option<u32>,
    #[serde(default)]
    pub any_version: bool,
    #[serde(default)]
    pub code_only: bool,
    #[serde(default)]
    pub dry_run: bool,
}

/// Result of running or planning `peanuts_build.py`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecompPackReport {
    pub ok: bool,
    pub dry_run: bool,
    pub exit_code: i32,
    pub pack_path: Option<String>,
    pub planned_commands: Vec<String>,
    pub red_lines: Vec<String>,
    pub log_tail: Vec<String>,
}

/// Options for [`recomp_diagnose`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecompDiagnoseOptions {
    pub log_path: PathBuf,
    #[serde(default)]
    pub logcat_path: Option<PathBuf>,
    #[serde(default)]
    pub exit_info_path: Option<PathBuf>,
    #[serde(default = "default_tail_lines")]
    pub tail_lines: u32,
}

fn default_tail_lines() -> u32 {
    20
}

/// One deterministic next fix suggestion derived from `log_digest.py`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DiagnoseAction {
    pub area: String,
    pub action: String,
    pub reason: String,
}

/// Normalized summary of a run log parsed via `log_digest.py --json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecompDiagnoseReport {
    pub ok: bool,
    pub stage_number: Option<u32>,
    pub stage_name: Option<String>,
    pub verdict_kind: String,
    pub verdict_label: String,
    pub verdict_sentence: Option<String>,
    pub verdict_rule: Option<String>,
    pub verdict_cause: Option<String>,
    pub verdict_doc: Option<String>,
    pub crash_text: Option<String>,
    pub first_game_frame: Option<String>,
    pub symptoms: Vec<String>,
    pub error_group_count: usize,
    pub recommended_actions: Vec<DiagnoseAction>,
    pub digest: Value,
}

/// Status of one stage along the 7-stage Recomp Workbench rope.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecompStageState {
    pub id: String,
    pub title: String,
    pub status: String,
    pub detail: String,
    pub command_hint: String,
}

/// Live 7-stage progress guide ("agent rope") calculated from disk state.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecompGuideReport {
    pub current_stage: String,
    pub next_command: String,
    pub next_mcp_tool: String,
    pub stages: Vec<RecompStageState>,
}

fn opt_clean(s: &Option<String>) -> Option<String> {
    s.as_deref().map(str::trim).filter(|t| !t.is_empty()).map(str::to_string)
}

fn normalize_env(cfg: &RecompEnvConfig) -> RecompEnvConfig {
    let mut engines = BTreeMap::new();
    for (k, v) in &cfg.engines {
        let kk = k.trim();
        let vv = v.trim();
        if !kk.is_empty() && !vv.is_empty() {
            engines.insert(kk.to_string(), vv.to_string());
        }
    }
    let mut peanuts_repo = opt_clean(&cfg.peanuts_repo);
    if let Some(p) = engines.get(DEFAULT_ENGINE_ID).cloned() {
        peanuts_repo = Some(p);
    } else if let Some(ref p) = peanuts_repo {
        engines.insert(DEFAULT_ENGINE_ID.to_string(), p.clone());
    }
    let active_engine = match opt_clean(&cfg.active_engine) {
        Some(id) if id == DEFAULT_ENGINE_ID || engines.contains_key(id.as_str()) => Some(id),
        Some(_) if engines.contains_key(DEFAULT_ENGINE_ID) => Some(DEFAULT_ENGINE_ID.to_string()),
        Some(id) => Some(id),
        None => Some(DEFAULT_ENGINE_ID.to_string()),
    };
    RecompEnvConfig {
        active_engine,
        peanuts_repo,
        prod_keys: opt_clean(&cfg.prod_keys),
        firmware: opt_clean(&cfg.firmware),
        python: opt_clean(&cfg.python),
        nximport_cli: opt_clean(&cfg.nximport_cli),
        work_root: opt_clean(&cfg.work_root),
        toolchain_dir: opt_clean(&cfg.toolchain_dir),
        engines,
    }
}

fn format_recomp_env_toml(cfg: &RecompEnvConfig) -> String {
    let norm = normalize_env(cfg);
    let mut out =
        String::from("# Local Mistel recompilation toolchain paths (this PC only)\nformat = \"mistel-recomp-env/1\"\n");
    for (k, v) in [
        ("active_engine", &norm.active_engine),
        ("peanuts_repo", &norm.peanuts_repo),
        ("prod_keys", &norm.prod_keys),
        ("firmware", &norm.firmware),
        ("python", &norm.python),
        ("nximport_cli", &norm.nximport_cli),
        ("work_root", &norm.work_root),
        ("toolchain_dir", &norm.toolchain_dir),
    ] {
        if let Some(val) = opt_clean(v) {
            out.push_str(&format!("{} = {}\n", toml_key(k), toml_string(&val)));
        }
    }
    if !norm.engines.is_empty() {
        out.push_str("\n[engines]\n");
        for (k, v) in &norm.engines {
            out.push_str(&format!("{} = {}\n", toml_key(k), toml_string(v)));
        }
    }
    out
}

/// Loads `recomp-env.toml` from Mistel's app config directory (empty defaults if not saved yet).
pub fn load_recomp_env(config_dir: &Path) -> Result<RecompEnvConfig> {
    let path = config_dir.join(ENV_FILE);
    if !path.is_file() {
        return Ok(normalize_env(&RecompEnvConfig::default()));
    }
    let bytes = read(&path)?;
    let text = String::from_utf8(bytes).map_err(|_| Error::Value(format!("{} is not valid UTF-8", path.display())))?;
    let parsed = mncf::parse_toml(&text)?;
    let pick = |k: &str| parsed.get(k).and_then(|v| v.as_str()).map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
    let mut engines = BTreeMap::new();
    if let Some(tbl) = parsed.get("engines").and_then(|v| v.as_table()) {
        for (k, v) in tbl.iter() {
            if let Some(s) = v.as_str().map(str::trim).filter(|s| !s.is_empty()) {
                engines.insert(k.to_string(), s.to_string());
            }
        }
    }
    Ok(normalize_env(&RecompEnvConfig {
        active_engine: pick("active_engine"),
        peanuts_repo: pick("peanuts_repo"),
        prod_keys: pick("prod_keys"),
        firmware: pick("firmware"),
        python: pick("python"),
        nximport_cli: pick("nximport_cli"),
        work_root: pick("work_root"),
        toolchain_dir: pick("toolchain_dir"),
        engines,
    }))
}

/// Validates and atomically writes `recomp-env.toml` (with LF line endings).
pub fn save_recomp_env(config_dir: &Path, cfg: &RecompEnvConfig) -> Result<RecompEnvConfig> {
    let normalized = normalize_env(cfg);
    std::fs::create_dir_all(config_dir).map_err(|e| io_error(config_dir, &e))?;
    let content = format_recomp_env_toml(&normalized);
    write_atomic(&config_dir.join(ENV_FILE), content.as_bytes())?;
    Ok(normalized)
}

/// Merges a saved config with optional per-call overrides.
pub fn merge_env(base: &RecompEnvConfig, over: Option<&RecompEnvConfig>) -> RecompEnvConfig {
    let Some(o) = over else {
        return normalize_env(base);
    };
    let mut engines = normalize_env(base).engines;
    for (k, v) in &o.engines {
        let kk = k.trim();
        let vv = v.trim();
        if !kk.is_empty() && !vv.is_empty() {
            engines.insert(kk.to_string(), vv.to_string());
        }
    }
    let peanuts_repo = opt_clean(&o.peanuts_repo).or_else(|| opt_clean(&base.peanuts_repo));
    if let Some(ref p) = opt_clean(&o.peanuts_repo) {
        engines.insert(DEFAULT_ENGINE_ID.to_string(), p.clone());
    }
    normalize_env(&RecompEnvConfig {
        active_engine: opt_clean(&o.active_engine).or_else(|| opt_clean(&base.active_engine)),
        peanuts_repo,
        prod_keys: opt_clean(&o.prod_keys).or_else(|| opt_clean(&base.prod_keys)),
        firmware: opt_clean(&o.firmware).or_else(|| opt_clean(&base.firmware)),
        python: opt_clean(&o.python).or_else(|| opt_clean(&base.python)),
        nximport_cli: opt_clean(&o.nximport_cli).or_else(|| opt_clean(&base.nximport_cli)),
        work_root: opt_clean(&o.work_root).or_else(|| opt_clean(&base.work_root)),
        toolchain_dir: opt_clean(&o.toolchain_dir).or_else(|| opt_clean(&base.toolchain_dir)),
        engines,
    })
}

fn resolve_engine_path(cfg: &RecompEnvConfig, engine_id: &str) -> Option<PathBuf> {
    if let Some(p) = cfg.engines.get(engine_id).map(|s| s.trim()).filter(|s| !s.is_empty()) {
        let pb = PathBuf::from(p);
        if pb.is_dir() {
            return Some(pb);
        }
    }
    if engine_id == DEFAULT_ENGINE_ID {
        if let Some(p) = opt_clean(&cfg.peanuts_repo) {
            let pb = PathBuf::from(p);
            if pb.is_dir() {
                return Some(pb);
            }
        }
        if let Ok(env_p) = std::env::var("PEANUTS_REPO") {
            let pb = PathBuf::from(env_p.trim());
            if pb.is_dir() {
                return Some(pb);
            }
        }
    }
    None
}

/// Directory layout of a `peanuts-native` repository checkout.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PeanutsRepoLayout {
    /// Restructured layout (`engine/peanuts/import`, `engine/host`, `packer/`, `games/`, `scripts/`).
    Restructured,
    /// Legacy layout (`dm/peanuts/import`, `dm/host`, `dm/tools/`, `dm/games/`, `peanuts/scripts/`).
    LegacyDm,
}

fn is_valid_packer_dir(dir: &Path) -> bool {
    if !dir.is_dir() {
        return false;
    }
    const MARKERS: &[&str] = &[
        "shader_split.py",
        "insn_census.py",
        "nso.py",
        "nso_syms.py",
        "loader_census.py",
        "log_digest.py",
        "nso_fnmap.py",
    ];
    if MARKERS.iter().any(|m| dir.join(m).is_file()) {
        return true;
    }
    std::fs::read_dir(dir).ok().is_some_and(|entries| {
        entries.flatten().any(|e| {
            let p = e.path();
            p.is_file()
                && p.extension().and_then(|s| s.to_str()).is_some_and(|ext| ext.eq_ignore_ascii_case("py"))
                && e.metadata().map(|m| m.len() > 0).unwrap_or(false)
        })
    })
}

fn is_valid_games_dir(dir: &Path) -> bool {
    if !dir.is_dir() {
        return false;
    }
    if dir.join("README.md").is_file() {
        return true;
    }
    std::fs::read_dir(dir).ok().is_some_and(|entries| entries.flatten().any(|e| e.file_name() != "__pycache__"))
}

fn is_valid_host_dir(dir: &Path) -> bool {
    if !dir.is_dir() {
        return false;
    }
    if ["Makefile", "CMakeLists.txt", "README.md"].iter().any(|m| dir.join(m).is_file()) {
        return true;
    }
    std::fs::read_dir(dir).ok().is_some_and(|entries| entries.flatten().any(|e| e.path().is_file()))
}

fn resolve_candidate_dir(repo: &Path, candidates: &[&str], is_valid: fn(&Path) -> bool) -> Option<PathBuf> {
    candidates
        .iter()
        .map(|rel| repo.join(rel))
        .find(|p| is_valid(p))
        .or_else(|| candidates.iter().map(|rel| repo.join(rel)).find(|p| p.is_dir()))
}

/// Detects whether a `peanuts-native` checkout uses the restructured or legacy `dm/` layout.
///
/// Restructured markers (`engine/peanuts/import/CMakeLists.txt`, populated `engine/host`,
/// populated `packer/`, populated `games/`, or `scripts/peanuts_build.py`) take precedence over
/// legacy `dm/` paths, while empty leftover directories do not trigger `Restructured`.
pub fn detect_repo_layout(repo: &Path) -> PeanutsRepoLayout {
    if resolve_importer_src_dir(repo).is_some_and(|p| p == repo.join("engine/peanuts/import"))
        || is_valid_host_dir(&repo.join("engine/host"))
        || is_valid_packer_dir(&repo.join("packer"))
        || is_valid_games_dir(&repo.join("games"))
        || repo.join("scripts/peanuts_build.py").is_file()
    {
        PeanutsRepoLayout::Restructured
    } else {
        PeanutsRepoLayout::LegacyDm
    }
}

/// Resolves the `nximport_cli` CMake source directory (`engine/peanuts/import` or `dm/peanuts/import`).
pub fn resolve_importer_src_dir(repo: &Path) -> Option<PathBuf> {
    ["engine/peanuts/import", "dm/peanuts/import"]
        .into_iter()
        .map(|rel| repo.join(rel))
        .find(|dir| dir.join("CMakeLists.txt").is_file())
}

/// Resolves the packer tools directory (`packer` or `dm/tools`).
pub fn resolve_packer_dir(repo: &Path) -> Option<PathBuf> {
    resolve_candidate_dir(repo, &["packer", "dm/tools"], is_valid_packer_dir)
}

/// Resolves the per-game profile directory (`games` or `dm/games`).
pub fn resolve_games_dir(repo: &Path) -> Option<PathBuf> {
    resolve_candidate_dir(repo, &["games", "dm/games"], is_valid_games_dir)
}

/// Resolves the native host C source directory (`engine/host` or `dm/host`).
pub fn resolve_host_dir(repo: &Path) -> Option<PathBuf> {
    resolve_candidate_dir(repo, &["engine/host", "dm/host"], is_valid_host_dir)
}

/// Resolves a repository tool or script across restructured (`scripts/`, `packer/`, `games/`) and
/// legacy (`peanuts/scripts/`, `dm/tools/`, `dm/gfx/tools/`, `dm/games/`) locations.
pub fn resolve_repo_tool(repo: &Path, filename: &str) -> Option<PathBuf> {
    const TOOL_DIRS: &[&str] =
        &["scripts", "packer", "games", "peanuts/scripts", "dm/tools", "dm/gfx/tools", "dm/games"];
    TOOL_DIRS.iter().map(|dir| repo.join(dir).join(filename)).find(|p| p.is_file())
}

fn default_importer_build_dir(repo: &Path) -> PathBuf {
    match detect_repo_layout(repo) {
        PeanutsRepoLayout::Restructured => repo.join(".build").join("nximport"),
        PeanutsRepoLayout::LegacyDm => repo.join("peanuts").join(".build").join("nximport"),
    }
}

fn host_dir_label(layout: PeanutsRepoLayout) -> &'static str {
    match layout {
        PeanutsRepoLayout::Restructured => "engine/host",
        PeanutsRepoLayout::LegacyDm => "dm/host",
    }
}

fn resolve_repo(cfg: &RecompEnvConfig) -> Option<PathBuf> {
    let active = cfg.active_engine.as_deref().map(str::trim).filter(|s| !s.is_empty()).unwrap_or(DEFAULT_ENGINE_ID);
    resolve_engine_path(cfg, active).or_else(|| {
        if active != DEFAULT_ENGINE_ID {
            resolve_engine_path(cfg, DEFAULT_ENGINE_ID)
        } else {
            None
        }
    })
}

fn valid_engine_id(id: &str) -> bool {
    !id.is_empty() && id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
}

/// Lists known target recomp engines and custom entries in `recomp-env.toml`.
pub fn list_engines(cfg: &RecompEnvConfig, engines_root: &Path) -> Vec<EngineDescriptor> {
    let norm = normalize_env(cfg);
    let active_id = norm.active_engine.as_deref().unwrap_or(DEFAULT_ENGINE_ID);
    let catalog = [
        (
            "peanuts",
            "Peanuts Native",
            "pnk",
            "supported",
            "Switch AArch64 native runtime for Android handhelds (.pnk)",
            Some(PEANUTS_OFFICIAL_REPO),
            Some(PEANUTS_DEFAULT_BRANCH),
        ),
        (
            "pc-native",
            "PC Native Recomp",
            "pnk",
            "planned",
            "Desktop native recomp target sharing Mistel projects (planned)",
            None,
            None,
        ),
    ];

    let mut out = Vec::new();
    let mut seen = Vec::new();
    for (id, name, format, status, summary, official_repo, default_branch) in catalog {
        seen.push(id.to_string());
        let resolved = resolve_engine_path(&norm, id);
        let configured_path =
            resolved.as_ref().map(|p| p.display().to_string()).or_else(|| norm.engines.get(id).cloned());
        out.push(EngineDescriptor {
            id: id.into(),
            name: name.into(),
            format: format.into(),
            status: status.into(),
            summary: summary.into(),
            official_repo: official_repo.map(str::to_string),
            default_branch: default_branch.map(str::to_string),
            connected: resolved.is_some(),
            active: active_id == id,
            local_path: configured_path,
            managed_default_path: engines_root.join(id).display().to_string(),
        });
    }

    for (id, path) in &norm.engines {
        if seen.iter().any(|s| s == id) {
            continue;
        }
        let pb = PathBuf::from(path);
        out.push(EngineDescriptor {
            id: id.clone(),
            name: id.clone(),
            format: "pnk".into(),
            status: "custom".into(),
            summary: "Custom local target engine checkout".into(),
            official_repo: None,
            default_branch: None,
            connected: pb.is_dir(),
            active: active_id == id,
            local_path: Some(path.clone()),
            managed_default_path: engines_root.join(id).display().to_string(),
        });
    }
    out
}

/// Connects an official or local target engine checkout and registers it in `recomp-env.toml`.
pub fn recomp_connect_engine(
    config_dir: &Path,
    engines_root: &Path,
    opts: &ConnectEngineOptions,
    runner: &dyn RecompRunner,
) -> Result<ConnectEngineReport> {
    let engine_id = opts.engine_id.trim().to_ascii_lowercase();
    if !valid_engine_id(&engine_id) {
        return Err(Error::Value(format!(
            "Invalid engine ID {:?}; use lowercase letters, digits, '-' or '_'.",
            opts.engine_id
        )));
    }
    let mut cfg = load_recomp_env(config_dir).unwrap_or_else(|_| normalize_env(&RecompEnvConfig::default()));

    if let Some(ref local) = opts.local_path {
        let cleaned = PathBuf::from(local.to_string_lossy().trim());
        if !opts.dry_run && !cleaned.is_dir() {
            return Err(Error::Value(format!("Engine folder does not exist: {}", cleaned.display())));
        }
        let repo_str = cleaned.display().to_string();
        let active = opts.set_active || cfg.active_engine.is_none();
        if !opts.dry_run {
            cfg.engines.insert(engine_id.clone(), repo_str.clone());
            if engine_id == DEFAULT_ENGINE_ID {
                cfg.peanuts_repo = Some(repo_str.clone());
            }
            if active {
                cfg.active_engine = Some(engine_id.clone());
            }
            save_recomp_env(config_dir, &cfg)?;
        }
        return Ok(ConnectEngineReport {
            ok: true,
            engine_id,
            action: "linked_local".into(),
            repo_path: repo_str,
            repo_url: None,
            branch: None,
            active,
            dry_run: opts.dry_run,
            planned_commands: Vec::new(),
            log_tail: Vec::new(),
        });
    }

    let (official_url, default_branch) = match engine_id.as_str() {
        DEFAULT_ENGINE_ID => (Some(PEANUTS_OFFICIAL_REPO), Some(PEANUTS_DEFAULT_BRANCH)),
        _ => (None, None),
    };
    let repo_url = opt_clean(&opts.repo_url).or_else(|| official_url.map(str::to_string)).ok_or_else(|| {
        Error::Value(format!(
            "No official repository URL configured for engine '{engine_id}'; provide a local folder or repository URL."
        ))
    })?;
    let branch =
        opt_clean(&opts.branch).or_else(|| default_branch.map(str::to_string)).unwrap_or_else(|| "main".into());
    let target_dir = opts.target_dir.clone().unwrap_or_else(|| engines_root.join(&engine_id));

    let is_existing_git = target_dir.join(".git").exists();
    if !opts.dry_run
        && !is_existing_git
        && target_dir.exists()
        && std::fs::read_dir(&target_dir).map(|mut it| it.next().is_some()).unwrap_or(false)
    {
        return Err(Error::Value(format!(
            "Target directory already exists and is not a git clone: {} (link it as a local folder instead).",
            target_dir.display()
        )));
    }

    let (action, args) = if is_existing_git {
        (
            "updated_repo".to_string(),
            vec!["-C".into(), target_dir.display().to_string(), "pull".into(), "--ff-only".into()],
        )
    } else {
        (
            "cloned_repo".to_string(),
            vec![
                "clone".into(),
                "--branch".into(),
                branch.clone(),
                "--depth".into(),
                "1".into(),
                repo_url.clone(),
                target_dir.display().to_string(),
            ],
        )
    };

    let git_bin = find_git_bin(&cfg);
    let resolved_git = match git_bin {
        Some(p) => p,
        None if opts.dry_run => PathBuf::from("git"),
        None => {
            return Err(Error::coded(
                "recomp.toolchain_missing",
                "git executable was not found; install Mistel's managed build tools or Git.",
            ))
        }
    };
    let planned_commands = vec![format_cmd(&resolved_git, &args)];
    let active = opts.set_active || cfg.active_engine.is_none();
    let repo_path = target_dir.display().to_string();

    if opts.dry_run {
        return Ok(ConnectEngineReport {
            ok: true,
            engine_id,
            action,
            repo_path,
            repo_url: Some(repo_url),
            branch: Some(branch),
            active,
            dry_run: true,
            planned_commands,
            log_tail: Vec::new(),
        });
    }

    if let Some(parent) = target_dir.parent() {
        std::fs::create_dir_all(parent).map_err(|e| io_error(parent, &e))?;
    }
    let out = runner.run(&resolved_git, &args, None, &[])?;
    let combined = format!("{}\n{}", out.stdout, out.stderr);
    let lines: Vec<String> = combined.lines().map(str::trim).filter(|l| !l.is_empty()).map(str::to_string).collect();
    let tail_start = lines.len().saturating_sub(30);
    let log_tail = lines[tail_start..].to_vec();
    if out.status != 0 {
        return Err(Error::Value(format!("git {} failed (exit {}): {}", action, out.status, log_tail.join(" | "))));
    }

    cfg.engines.insert(engine_id.clone(), repo_path.clone());
    if engine_id == DEFAULT_ENGINE_ID {
        cfg.peanuts_repo = Some(repo_path.clone());
    }
    if active {
        cfg.active_engine = Some(engine_id.clone());
    }
    save_recomp_env(config_dir, &cfg)?;

    Ok(ConnectEngineReport {
        ok: true,
        engine_id,
        action,
        repo_path,
        repo_url: Some(repo_url),
        branch: Some(branch),
        active,
        dry_run: false,
        planned_commands,
        log_tail,
    })
}

fn find_in_path(names: &[&str]) -> Option<PathBuf> {
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        for &name in names {
            let candidate = dir.join(name);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

fn home_dir() -> Option<PathBuf> {
    std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")).filter(|s| !s.is_empty()).map(PathBuf::from)
}

fn resolve_prod_keys(cfg: &RecompEnvConfig) -> Option<PathBuf> {
    if let Some(p) = opt_clean(&cfg.prod_keys) {
        let pb = PathBuf::from(p);
        if pb.is_file() {
            return Some(pb);
        }
    }
    if let Ok(env_p) = std::env::var("NX_KEYS") {
        let pb = PathBuf::from(env_p.trim());
        if pb.is_file() {
            return Some(pb);
        }
    }
    if let Some(h) = home_dir() {
        let pb = h.join(".switch").join("prod.keys");
        if pb.is_file() {
            return Some(pb);
        }
    }
    None
}

fn resolve_firmware(cfg: &RecompEnvConfig) -> Option<PathBuf> {
    let p = opt_clean(&cfg.firmware)?;
    let pb = PathBuf::from(p);
    if pb.is_dir() || pb.is_file() {
        Some(pb)
    } else {
        None
    }
}

fn resolve_toolchain_root(cfg: &RecompEnvConfig) -> Option<PathBuf> {
    if let Some(p) = opt_clean(&cfg.toolchain_dir) {
        let pb = PathBuf::from(p);
        if pb.is_dir() {
            return Some(pb);
        }
    }
    if let Ok(env_p) = std::env::var("MISTEL_TOOLCHAIN_DIR") {
        let pb = PathBuf::from(env_p.trim());
        if pb.is_dir() {
            return Some(pb);
        }
    }
    None
}

/// Ordered search directories inside Mistel's managed zero-install toolchain root.
pub fn managed_toolchain_bin_dirs(root: &Path) -> Vec<PathBuf> {
    let mut out = vec![root.join("bin"), root.join("env")];
    if cfg!(windows) {
        out.push(root.join("env").join("Scripts"));
        out.push(root.join("env").join("Library").join("bin"));
        out.push(root.join("env").join("Library").join("cmd"));
        out.push(root.join("env").join("Library").join("mingw-w64").join("bin"));
    } else {
        out.push(root.join("env").join("bin"));
    }
    out
}

fn find_in_dirs(dirs: &[PathBuf], names: &[&str]) -> Option<PathBuf> {
    for dir in dirs {
        for &name in names {
            let candidate = dir.join(name);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

fn is_windows_store_python_stub(path: &Path) -> bool {
    if !cfg!(windows) {
        return false;
    }
    let lower = path.display().to_string().to_ascii_lowercase();
    lower.contains("\\windowsapps\\") || lower.contains("/windowsapps/")
}

/// Locates a usable Python interpreter (managed environment first, skipping Windows Store stubs).
pub fn resolve_python(cfg: &RecompEnvConfig) -> Option<PathBuf> {
    if let Some(p) = opt_clean(&cfg.python) {
        let pb = PathBuf::from(p);
        if pb.is_file() && !is_windows_store_python_stub(&pb) {
            return Some(pb);
        }
    }
    if let Some(root) = resolve_toolchain_root(cfg) {
        let dirs = managed_toolchain_bin_dirs(&root);
        let names = if cfg!(windows) { &["python.exe"][..] } else { &["python3", "python"][..] };
        if let Some(p) = find_in_dirs(&dirs, names) {
            return Some(p);
        }
    }
    let path_var = std::env::var_os("PATH")?;
    let names = if cfg!(windows) { &["python.exe", "python3.exe"][..] } else { &["python3", "python"][..] };
    for dir in std::env::split_paths(&path_var) {
        for &name in names {
            let candidate = dir.join(name);
            if candidate.is_file() && !is_windows_store_python_stub(&candidate) {
                return Some(candidate);
            }
        }
    }
    None
}

fn resolve_nximport_cli(cfg: &RecompEnvConfig, repo: Option<&Path>) -> Option<PathBuf> {
    if let Some(p) = opt_clean(&cfg.nximport_cli) {
        let pb = PathBuf::from(p);
        if pb.is_file() {
            return Some(pb);
        }
    }
    if let Ok(env_p) = std::env::var("NX_IMPORTER") {
        let pb = PathBuf::from(env_p.trim());
        if pb.is_file() {
            return Some(pb);
        }
    }
    let exe = if cfg!(windows) { "nximport_cli.exe" } else { "nximport_cli" };
    if let Some(root) = resolve_toolchain_root(cfg) {
        if let Some(p) = find_in_dirs(&managed_toolchain_bin_dirs(&root), &[exe]) {
            return Some(p);
        }
    }
    if let Some(r) = repo {
        let primary = default_importer_build_dir(r);
        let fallback = match detect_repo_layout(r) {
            PeanutsRepoLayout::Restructured => r.join("peanuts").join(".build").join("nximport"),
            PeanutsRepoLayout::LegacyDm => r.join(".build").join("nximport"),
        };
        for base in [primary, fallback] {
            for rel in [base.join("Release").join(exe), base.join(exe)] {
                if rel.is_file() {
                    return Some(rel);
                }
            }
        }
    }
    find_in_path(&[exe])
}

fn quote_arg(s: &str) -> String {
    if s.is_empty() || s.chars().any(|c| c.is_whitespace() || c == '"') {
        format!("\"{}\"", s.replace('"', "\\\""))
    } else {
        s.to_string()
    }
}

fn format_cmd(program: &Path, args: &[String]) -> String {
    let mut parts = vec![quote_arg(&program.display().to_string())];
    for a in args {
        parts.push(quote_arg(a));
    }
    parts.join(" ")
}

/// Checks whether the local Peanuts toolchain, keys, firmware, and Python environment are ready.
pub fn recomp_doctor(cfg: &RecompEnvConfig) -> RecompDoctorReport {
    let repo = resolve_repo(cfg);
    let keys = resolve_prod_keys(cfg);
    let title_keys_beside = keys.as_ref().and_then(|k| k.parent()).is_some_and(|p| p.join("title.keys").is_file());
    let firmware = resolve_firmware(cfg);
    let python = resolve_python(cfg);
    let nximport = resolve_nximport_cli(cfg, repo.as_deref());

    let check_tool = |filename: &str| repo.as_deref().and_then(|r| resolve_repo_tool(r, filename));
    let peanuts_build = check_tool("peanuts_build.py");
    let pack_android = check_tool("pack_android.py");
    let log_digest = check_tool("log_digest.py");
    let insn_census = check_tool("insn_census.py");
    let nso_syms = check_tool("nso_syms.py");
    let loader_census = check_tool("loader_census.py");
    let survey_ok = insn_census.is_some() && nso_syms.is_some() && loader_census.is_some();

    let items = vec![
        DoctorCheckItem {
            id: "peanuts_repo".into(),
            ok: repo.is_some(),
            required: true,
            resolved_path: repo.as_ref().map(|p| p.display().to_string()),
            detail: if repo.is_some() {
                "Active engine repository checkout found.".into()
            } else {
                "Connect official Peanuts Native or link local checkout in Settings -> Engines and keys.".into()
            },
        },
        DoctorCheckItem {
            id: "prod_keys".into(),
            ok: keys.is_some(),
            required: true,
            resolved_path: keys.as_ref().map(|p| p.display().to_string()),
            detail: if keys.is_some() {
                "Local prod.keys file located (never copied into kits or repos).".into()
            } else {
                "Configure local prod.keys in Settings -> Engines and keys to decrypt .nsp/.xci files.".into()
            },
        },
        DoctorCheckItem {
            id: "firmware".into(),
            ok: firmware.is_some(),
            required: false,
            resolved_path: firmware.as_ref().map(|p| p.display().to_string()),
            detail: if firmware.is_some() {
                "Local Switch firmware path configured for shared system font extraction.".into()
            } else {
                "Optional: configure Switch firmware folder or .zip for shared system fonts.".into()
            },
        },
        DoctorCheckItem {
            id: "nximport_cli".into(),
            ok: nximport.is_some(),
            required: true,
            resolved_path: nximport.as_ref().map(|p| p.display().to_string()),
            detail: if nximport.is_some() {
                "nximport_cli binary ready for .nsp/.xci probe, .nup pack, and ExeFS extraction.".into()
            } else {
                "nximport_cli not built yet; build engine/peanuts/import (or dm/peanuts/import) or run peanuts_build.py once."
                    .into()
            },
        },
        DoctorCheckItem {
            id: "python".into(),
            ok: python.is_some(),
            required: true,
            resolved_path: python.as_ref().map(|p| p.display().to_string()),
            detail: if python.is_some() {
                "Python interpreter ready for survey, pack, and log_digest.".into()
            } else {
                "Set python to the environment Python interpreter.".into()
            },
        },
        DoctorCheckItem {
            id: "peanuts_build".into(),
            ok: peanuts_build.is_some() && pack_android.is_some(),
            required: true,
            resolved_path: peanuts_build.as_ref().map(|p| p.display().to_string()),
            detail: if peanuts_build.is_some() && pack_android.is_some() {
                "peanuts_build.py and scripts/pack_android.py ready.".into()
            } else {
                "Missing peanuts_build.py (scripts/ or peanuts/scripts/) or scripts/pack_android.py inside peanuts_repo."
                    .into()
            },
        },
        DoctorCheckItem {
            id: "survey_tools".into(),
            ok: survey_ok,
            required: true,
            resolved_path: insn_census.as_ref().map(|p| p.display().to_string()),
            detail: if survey_ok {
                "insn_census.py, nso_syms.py, and loader_census.py ready.".into()
            } else {
                "Missing one or more census scripts under packer/ or dm/tools/.".into()
            },
        },
        DoctorCheckItem {
            id: "log_digest".into(),
            ok: log_digest.is_some(),
            required: true,
            resolved_path: log_digest.as_ref().map(|p| p.display().to_string()),
            detail: if log_digest.is_some() {
                "log_digest.py ready for structured run log diagnosis.".into()
            } else {
                "Missing log_digest.py (scripts/, packer/, or dm/tools/) inside peanuts_repo.".into()
            },
        },
    ];

    let mut warnings = Vec::new();
    if cfg.firmware.as_deref().is_some_and(|s| !s.trim().is_empty()) && firmware.is_none() {
        warnings.push("Configured firmware path does not exist on disk.".into());
    }
    if cfg.peanuts_repo.as_deref().is_some_and(|s| !s.trim().is_empty()) && repo.is_none() {
        warnings.push("Configured peanuts_repo directory does not exist on disk.".into());
    }
    if cfg.prod_keys.as_deref().is_some_and(|s| !s.trim().is_empty()) && keys.is_none() {
        warnings.push("Configured prod_keys file does not exist on disk.".into());
    }

    // Ensure items vector never warns unused mutation in future edits
    let _ = items.len();

    RecompDoctorReport {
        ready_for_ingest: nximport.is_some() && keys.is_some(),
        ready_for_survey: python.is_some() && survey_ok,
        ready_for_pack: python.is_some() && peanuts_build.is_some() && pack_android.is_some(),
        ready_for_diagnose: python.is_some() && log_digest.is_some(),
        has_title_keys_beside: title_keys_beside,
        items,
        warnings,
    }
}

/// Parses stdout from `nximport_cli probe <inputs...>` into structured title records.
pub fn parse_nximport_probe_output(stdout: &str) -> Vec<ProbedTitle> {
    let mut current_file = String::new();
    let mut out = Vec::new();
    for raw in stdout.lines() {
        let trimmed = raw.trim_end();
        if !raw.starts_with(' ') && !raw.starts_with('\t') && !trimmed.is_empty() {
            if let Some(idx) = trimmed.rfind("  (") {
                current_file = trimmed[..idx].trim().to_string();
            }
            continue;
        }
        let s = raw.trim();
        if !s.starts_with("title ") {
            continue;
        }
        if let Some(parsed) = parse_probe_line(&current_file, s) {
            out.push(parsed);
        }
    }
    out
}

fn parse_probe_line(file_path: &str, line: &str) -> Option<ProbedTitle> {
    // Format from nximport_cli.c:
    // title %s  app %s  kind %s  version %u  name "%s"  publisher "%s"
    let rest = line.strip_prefix("title ")?;
    let (title_id, rest) = split_token_after(rest, "app ")?;
    let (app_id, rest) = split_token_after(rest, "kind ")?;
    let (kind, rest) = split_token_after(rest, "version ")?;
    let (ver_str, rest) = split_token_after(rest, "name \"")?;
    let version = ver_str.parse::<u32>().ok()?;
    let (name, rest) = rest.split_once("\"  publisher \"")?;
    let publisher = rest.strip_suffix('"').unwrap_or(rest);
    Some(ProbedTitle {
        file_path: file_path.to_string(),
        title_id: title_id.to_ascii_uppercase(),
        app_id: app_id.to_ascii_uppercase(),
        kind: kind.to_string(),
        version,
        name: name.to_string(),
        publisher: publisher.to_string(),
    })
}

fn split_token_after<'a>(s: &'a str, marker: &str) -> Option<(&'a str, &'a str)> {
    let idx = s.find(marker)?;
    let tok = s[..idx].trim();
    let rest = &s[idx + marker.len()..];
    Some((tok, rest))
}

fn group_probed_titles(entries: Vec<ProbedTitle>) -> Vec<ProbedAppGroup> {
    let mut map: BTreeMap<String, Vec<ProbedTitle>> = BTreeMap::new();
    for e in entries {
        map.entry(e.app_id.clone()).or_default().push(e);
    }
    let mut groups = Vec::with_capacity(map.len());
    for (app_id, list) in map {
        let has_base = list.iter().any(|e| e.kind == "base");
        let latest_update_version = list.iter().filter(|e| e.kind == "update").map(|e| e.version).max();
        let dlc_count = list.iter().filter(|e| e.kind == "dlc").count();
        let name = list
            .iter()
            .filter(|e| !e.name.trim().is_empty())
            .max_by_key(|e| (e.kind == "update", e.version))
            .map(|e| e.name.clone())
            .unwrap_or_else(|| app_id.clone());
        groups.push(ProbedAppGroup { app_id, name, has_base, latest_update_version, dlc_count, entries: list });
    }
    groups
}

fn require_nximport_and_keys(cfg: &RecompEnvConfig) -> Result<(PathBuf, Option<PathBuf>)> {
    let repo = resolve_repo(cfg);
    let nximport = resolve_nximport_cli(cfg, repo.as_deref()).ok_or_else(|| {
        Error::coded(
            "recomp.importer_missing",
            "nximport_cli is not installed yet; install Mistel's managed build tools automatically.",
        )
    })?;
    let keys = resolve_prod_keys(cfg);
    Ok((nximport, keys))
}

fn build_nximport_args(keys: Option<&Path>, subcommand: &str, rest: &[String]) -> Vec<String> {
    let mut args = Vec::with_capacity(rest.len() + 3);
    if subcommand != "verify" && subcommand != "cat" {
        if let Some(k) = keys {
            args.push("--keys".into());
            args.push(k.display().to_string());
        }
    }
    args.push(subcommand.into());
    args.extend(rest.iter().cloned());
    args
}

/// Probes Switch container files (`.nsp`, `.xci`, including update NSPs and DLC) using `nximport_cli`.
pub fn recomp_probe(cfg: &RecompEnvConfig, inputs: &[PathBuf], runner: &dyn RecompRunner) -> Result<RecompProbeReport> {
    if inputs.is_empty() {
        return Err(Error::Value("Provide at least one .nsp or .xci file to probe.".into()));
    }
    let (nximport, keys) = require_nximport_and_keys(cfg)?;
    if keys.is_none() {
        return Err(Error::coded(
            "recomp.keys_missing",
            "Local prod.keys file was not found; select prod.keys to decrypt .nsp/.xci files.",
        ));
    }
    let mut rest = Vec::with_capacity(inputs.len());
    for p in inputs {
        if !p.exists() {
            return Err(Error::Value(format!("Input file does not exist: {}", p.display())));
        }
        rest.push(p.display().to_string());
    }
    let args = build_nximport_args(keys.as_deref(), "probe", &rest);
    let out = runner.run(&nximport, &args, None, &[])?;
    let mut warnings = Vec::new();
    if !out.stderr.trim().is_empty() {
        for line in out.stderr.lines().map(str::trim).filter(|l| !l.is_empty()) {
            warnings.push(line.to_string());
        }
    }
    let entries = parse_nximport_probe_output(&out.stdout);
    let groups = group_probed_titles(entries.clone());
    Ok(RecompProbeReport {
        ok: out.status == 0 && !entries.is_empty(),
        total_entries: entries.len(),
        groups,
        raw_output: out.stdout,
        warnings,
    })
}

/// Selects ExeFS entry paths from `nximport_cli verify <nup>` output (newest `update/<ver>/exefs/*` else `base/exefs/*`).
fn pick_exefs_entries_from_verify(verify_stdout: &str) -> Vec<(String, String)> {
    let mut by_pkg: BTreeMap<(u8, u32, String), Vec<(String, String)>> = BTreeMap::new();
    for line in verify_stdout.lines() {
        let cols: Vec<&str> = line.split_whitespace().collect();
        if cols.len() < 4 {
            continue;
        }
        let path = cols[3];
        if let Some(name) = path.strip_prefix("base/exefs/") {
            if !name.is_empty() {
                by_pkg.entry((0, 0, "base/exefs".into())).or_default().push((path.to_string(), name.to_string()));
            }
        } else if let Some(rest) = path.strip_prefix("update/") {
            if let Some((ver_str, member)) = rest.split_once("/exefs/") {
                if let Ok(ver) = ver_str.parse::<u32>() {
                    if !member.is_empty() {
                        by_pkg
                            .entry((1, ver, format!("update/{ver}/exefs")))
                            .or_default()
                            .push((path.to_string(), member.to_string()));
                    }
                }
            }
        }
    }
    by_pkg.into_iter().next_back().map(|(_, v)| v).unwrap_or_default()
}

/// Runs or dry-runs Switch container ingest: `.nsp`/`.xci` -> `.nup` + ExeFS extraction (+ optional firmware fonts).
pub fn recomp_ingest(
    cfg: &RecompEnvConfig,
    opts: &RecompIngestOptions,
    runner: &dyn RecompRunner,
) -> Result<RecompIngestReport> {
    if opts.inputs.is_empty() {
        return Err(Error::Value("Provide at least one .nsp, .xci, or .nup input.".into()));
    }
    let (nximport, keys) = require_nximport_and_keys(cfg)?;
    let out_dir = &opts.out_dir;
    let is_single_nup = opts.inputs.len() == 1
        && opts.inputs[0].extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("nup"));

    if !is_single_nup && keys.is_none() {
        return Err(Error::coded(
            "recomp.keys_missing",
            "Local prod.keys file was not found; select prod.keys to ingest .nsp/.xci files.",
        ));
    }
    for inp in &opts.inputs {
        if !inp.exists() {
            return Err(Error::Value(format!("Input path does not exist: {}", inp.display())));
        }
    }

    let mut planned = Vec::new();
    let mut notes = Vec::new();
    let mut warnings = Vec::new();

    // Determine base_title_id (explicit, or from probe if live, else placeholder in dry-run).
    let mut base_tid =
        opts.base_title_id.as_deref().map(str::trim).filter(|s| !s.is_empty()).map(|s| s.to_ascii_uppercase());
    if !is_single_nup && base_tid.is_none() {
        let probe_args = build_nximport_args(
            keys.as_deref(),
            "probe",
            &opts.inputs.iter().map(|p| p.display().to_string()).collect::<Vec<_>>(),
        );
        planned.push(format_cmd(&nximport, &probe_args));
        if !opts.dry_run {
            let probe = recomp_probe(cfg, &opts.inputs, runner)?;
            warnings.extend(probe.warnings);
            if let Some(grp) = probe.groups.first() {
                base_tid = Some(grp.app_id.clone());
                if probe.groups.len() > 1 {
                    warnings.push("Multiple applications found in inputs; using the first base title ID.".into());
                }
            } else {
                return Err(Error::Value("Could not determine a base Title ID from probed containers.".into()));
            }
        }
    }

    let tid_tag = base_tid.clone().unwrap_or_else(|| "0100000000000000".into());
    let nup_path = if is_single_nup { opts.inputs[0].clone() } else { out_dir.join(format!("{tid_tag}.nup")) };
    let exefs_dir = out_dir.join("exefs");
    let firmware_fonts_dir =
        resolve_firmware(cfg).filter(|_| opts.extract_firmware_fonts).map(|_| out_dir.join("firmware-fonts"));

    if !is_single_nup {
        let mut rest = vec![nup_path.display().to_string(), tid_tag.to_ascii_lowercase()];
        for inp in &opts.inputs {
            rest.push(inp.display().to_string());
        }
        let args = build_nximport_args(keys.as_deref(), "nup", &rest);
        planned.push(format_cmd(&nximport, &args));
        if !opts.dry_run {
            std::fs::create_dir_all(out_dir).map_err(|e| io_error(out_dir, &e))?;
            let res = runner.run(&nximport, &args, None, &[])?;
            if res.status != 0 {
                return Err(Error::Value(format!(
                    "nximport_cli nup failed (exit {}): {}",
                    res.status,
                    res.stderr.trim()
                )));
            }
            notes.push(format!("Built .nup container at {}", nup_path.display()));
        }
    } else {
        notes.push(format!("Using existing .nup input {}", nup_path.display()));
    }

    if let (Some(fw), Some(fonts_out)) = (resolve_firmware(cfg), firmware_fonts_dir.as_ref()) {
        let args =
            build_nximport_args(keys.as_deref(), "fonts", &[fw.display().to_string(), fonts_out.display().to_string()]);
        planned.push(format_cmd(&nximport, &args));
        if !opts.dry_run {
            std::fs::create_dir_all(fonts_out).map_err(|e| io_error(fonts_out, &e))?;
            let res = runner.run(&nximport, &args, None, &[])?;
            if res.status != 0 {
                warnings.push(format!("Firmware font extraction failed (exit {}): {}", res.status, res.stderr.trim()));
            } else {
                notes.push(format!("Extracted shared system fonts to {}", fonts_out.display()));
            }
        }
    } else if opts.extract_firmware_fonts {
        warnings.push("Firmware font extraction requested, but no valid firmware path is configured.".into());
    }

    let verify_args = build_nximport_args(None, "verify", &[nup_path.display().to_string()]);
    planned.push(format_cmd(&nximport, &verify_args));

    let mut extracted_modules = Vec::new();
    let mut dump_report = None;
    let mut main_build_id_16 = None;

    if !opts.dry_run {
        std::fs::create_dir_all(&exefs_dir).map_err(|e| io_error(&exefs_dir, &e))?;
        let ver = runner.run(&nximport, &verify_args, None, &[])?;
        if ver.status != 0 {
            return Err(Error::Value(format!(
                "nximport_cli verify failed (exit {}): {}",
                ver.status,
                ver.stderr.trim()
            )));
        }
        let exefs_entries = pick_exefs_entries_from_verify(&ver.stdout);
        if exefs_entries.is_empty() {
            warnings.push("No ExeFS members listed inside .nup.".into());
        }
        for (inner_path, member) in exefs_entries {
            if member.contains("..") || member.contains('/') || member.contains('\\') {
                continue;
            }
            let dest = exefs_dir.join(&member);
            let cat_args = build_nximport_args(
                None,
                "cat",
                &[nup_path.display().to_string(), inner_path, dest.display().to_string()],
            );
            planned.push(format_cmd(&nximport, &cat_args));
            let res = runner.run(&nximport, &cat_args, None, &[])?;
            if res.status != 0 {
                warnings.push(format!("Failed to extract {}: {}", member, res.stderr.trim()));
            } else {
                extracted_modules.push(member);
            }
        }
        if !extracted_modules.is_empty() {
            let insp = inspect_dump(out_dir)?;
            main_build_id_16 = insp.main_build_id_16.clone();
            if base_tid.is_none() {
                base_tid = insp.title_id.clone();
            }
            dump_report = Some(insp);
        }
    }

    Ok(RecompIngestReport {
        ok: true,
        dry_run: opts.dry_run,
        base_title_id: base_tid,
        nup_path: nup_path.display().to_string(),
        exefs_dir: exefs_dir.display().to_string(),
        firmware_fonts_dir: firmware_fonts_dir.map(|p| p.display().to_string()),
        extracted_modules,
        main_build_id_16,
        dump_report,
        planned_commands: planned,
        notes,
        warnings,
    })
}

fn resolve_exefs_dir(work_or_exefs: &Path) -> Result<(PathBuf, PathBuf)> {
    let direct_main = work_or_exefs.join("main");
    let nested = work_or_exefs.join("exefs");
    if direct_main.is_file() || work_or_exefs.file_name().is_some_and(|n| n.eq_ignore_ascii_case("exefs")) {
        let parent = work_or_exefs.parent().unwrap_or(work_or_exefs).to_path_buf();
        Ok((parent, work_or_exefs.to_path_buf()))
    } else if nested.is_dir() {
        Ok((work_or_exefs.to_path_buf(), nested))
    } else {
        Err(Error::Value(format!(
            "Could not find exefs/ folder under {}. Run recomp ingest first.",
            work_or_exefs.display()
        )))
    }
}

/// Runs or dry-runs `insn_census.py`, `nso_syms.py`, and `loader_census.py` against local ExeFS modules.
pub fn recomp_survey(
    cfg: &RecompEnvConfig,
    opts: &RecompSurveyOptions,
    runner: &dyn RecompRunner,
) -> Result<RecompSurveyReport> {
    let repo = resolve_repo(cfg)
        .ok_or_else(|| Error::coded("recomp.engine_missing", "Target engine repository is not connected yet."))?;
    let python = resolve_python(cfg)
        .ok_or_else(|| Error::coded("recomp.python_missing", "Python runtime is not installed yet."))?;
    let (work_dir, exefs_dir) = resolve_exefs_dir(&opts.work_or_exefs_dir)?;
    let main_nso = exefs_dir.join("main");
    if !opts.dry_run && !main_nso.is_file() {
        return Err(Error::Value(format!("Missing main NSO at {}", main_nso.display())));
    }

    let require_tool = |name: &str| -> Result<PathBuf> {
        resolve_repo_tool(&repo, name)
            .ok_or_else(|| Error::Value(format!("Missing survey tool {name} under {}", repo.display())))
    };
    let insn_py = require_tool("insn_census.py")?;
    let syms_py = require_tool("nso_syms.py")?;
    let loader_py = require_tool("loader_census.py")?;
    let layout = detect_repo_layout(&repo);
    let host_dir = resolve_host_dir(&repo).unwrap_or_else(|| repo.join(host_dir_label(layout)));

    let args_insn = vec![insn_py.display().to_string(), main_nso.display().to_string()];
    let ref_arg = opts.reference_exefs_dir.as_ref().map(|p| p.display().to_string()).unwrap_or_else(|| "-".into());
    let args_syms =
        vec![syms_py.display().to_string(), host_dir.display().to_string(), ref_arg, exefs_dir.display().to_string()];
    let args_loader = vec![loader_py.display().to_string(), main_nso.display().to_string()];

    let mut planned_commands =
        vec![format_cmd(&python, &args_insn), format_cmd(&python, &args_syms), format_cmd(&python, &args_loader)];

    let romfs_dir = work_dir.join("romfs");
    let romfs_manifest = work_dir.join("romfs_manifest.tsv");
    let has_romfs_dir = romfs_dir.is_dir();
    let has_manifest = romfs_manifest.is_file();
    let guess_py = resolve_repo_tool(&repo, "profile_guess.py");
    let split_py = resolve_repo_tool(&repo, "shader_split.py");
    let mut args_guess: Option<Vec<String>> = None;
    let mut missing_romfs_tools = Vec::new();
    if has_romfs_dir || has_manifest {
        let romfs_arg = if has_manifest { &romfs_manifest } else { &romfs_dir };
        if let Some(ref guess_path) = guess_py {
            let g_args = vec![
                guess_path.display().to_string(),
                exefs_dir.display().to_string(),
                romfs_arg.display().to_string(),
            ];
            planned_commands.push(format_cmd(&python, &g_args));
            args_guess = Some(g_args);
        } else {
            missing_romfs_tools
                .push(format!("Skipped profile_guess.py: not found under {} (games/ or dm/games/).", repo.display()));
        }
        if has_romfs_dir {
            if let Some(ref split_path) = split_py {
                let s_args = vec![
                    split_path.display().to_string(),
                    romfs_dir.display().to_string(),
                    main_nso.display().to_string(),
                    work_dir.join("shaders_pkg").display().to_string(),
                    work_dir.join("shader_map.tsv").display().to_string(),
                    work_dir.join("shader_facts.tsv").display().to_string(),
                    work_dir.join("shader_pairs.tsv").display().to_string(),
                ];
                planned_commands.push(format_cmd(&python, &s_args));
            } else {
                missing_romfs_tools.push(format!(
                    "Skipped shader_split.py: not found under {} (packer/ or dm/gfx/tools/).",
                    repo.display()
                ));
            }
        }
    }

    let mut insn_counts = BTreeMap::new();
    let mut syms_summary = Vec::new();
    let mut loader_summary = Vec::new();
    let mut profile_guess_lines = Vec::new();
    let mut warnings = Vec::new();
    let mut checklist = Vec::new();

    if !opts.dry_run {
        let r_insn = runner.run(&python, &args_insn, Some(&repo), &[])?;
        if r_insn.status != 0 {
            warnings.push(format!("insn_census.py exited {}: {}", r_insn.status, r_insn.stderr.trim()));
        }
        for line in r_insn.stdout.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            if let Some((k, v)) = trimmed.split_once(':') {
                if let Ok(num) = v.split_whitespace().next().unwrap_or("").parse::<u64>() {
                    insn_counts.insert(k.trim().to_string(), num);
                }
            }
        }

        let r_syms = runner.run(&python, &args_syms, Some(&repo), &[])?;
        if r_syms.status != 0 {
            warnings.push(format!("nso_syms.py exited {}: {}", r_syms.status, r_syms.stderr.trim()));
        }
        syms_summary =
            r_syms.stdout.lines().map(str::trim).filter(|l| !l.is_empty()).take(25).map(str::to_string).collect();

        let r_loader = runner.run(&python, &args_loader, Some(&repo), &[])?;
        if r_loader.status != 0 {
            warnings.push(format!("loader_census.py exited {}: {}", r_loader.status, r_loader.stderr.trim()));
        }
        loader_summary =
            r_loader.stdout.lines().map(str::trim).filter(|l| !l.is_empty()).take(25).map(str::to_string).collect();

        warnings.extend(missing_romfs_tools);
        if let Some(ref g_args) = args_guess {
            let r_guess = runner.run(&python, g_args, Some(&repo), &[])?;
            if r_guess.status != 0 {
                warnings.push(format!("profile_guess.py exited {}: {}", r_guess.status, r_guess.stderr.trim()));
            }
            profile_guess_lines = r_guess
                .stdout
                .lines()
                .map(str::trim_end)
                .filter(|l| !l.trim().is_empty())
                .map(str::to_string)
                .collect();
            checklist.push(SurveyChecklistItem {
                area: "Profile guess".into(),
                status: if profile_guess_lines.is_empty() { "check".into() } else { "ready".into() },
                summary: format!("{} line(s) from profile_guess.py.", profile_guess_lines.len()),
                next_hint: "Review guessed modules and memory layout; run shader_split.py to build shader maps.".into(),
            });
        }

        checklist.push(SurveyChecklistItem {
            area: "Rewriter sites".into(),
            status: if insn_counts.is_empty() { "check".into() } else { "ready".into() },
            summary: format!("{} instruction metric(s) collected from main.", insn_counts.len()),
            next_hint: "Run `peanuts_build.py` or `patch_nso.py` and verify rewritten counts match insn_census.".into(),
        });
        checklist.push(SurveyChecklistItem {
            area: "Host HLE imports".into(),
            status: "review".into(),
            summary: format!("{} symbol summary line(s) from nso_syms.py.", syms_summary.len()),
            next_hint: format!(
                "Any unhooked IPC symbol reaching nn::sm::Initialize needs a hook in {}/.",
                host_dir_label(layout)
            ),
        });
        checklist.push(SurveyChecklistItem {
            area: "Graphics loader".into(),
            status: "review".into(),
            summary: format!("{} loader line(s) from loader_census.py.", loader_summary.len()),
            next_hint: "Check NVN / GL slots reached outside the bootstrap loader.".into(),
        });
    } else {
        checklist.push(SurveyChecklistItem {
            area: "Dry run".into(),
            status: "planned".into(),
            summary: "Prepared insn_census, nso_syms, and loader_census commands.".into(),
            next_hint: "Switch to Live (or omit --dry-run) to execute and save survey-summary.json.".into(),
        });
    }

    let mut report = RecompSurveyReport {
        ok: true,
        dry_run: opts.dry_run,
        exefs_dir: exefs_dir.display().to_string(),
        summary_json_path: None,
        insn_counts,
        syms_summary,
        loader_summary,
        profile_guess_lines,
        checklist,
        planned_commands,
        warnings,
    };

    if !opts.dry_run {
        let out_file = work_dir.join("survey-summary.json");
        report.summary_json_path = Some(out_file.display().to_string());
        let json = serde_json::to_vec_pretty(&report).map_err(|e| Error::Value(e.to_string()))?;
        write_atomic(&out_file, &json)?;
    }

    Ok(report)
}

/// Locates `git` inside Mistel's managed toolchain root first, then PATH.
pub fn find_git_bin(cfg: &RecompEnvConfig) -> Option<PathBuf> {
    let names = if cfg!(windows) { &["git.exe", "git"][..] } else { &["git"][..] };
    if let Some(root) = resolve_toolchain_root(cfg) {
        if let Some(p) = find_in_dirs(&managed_toolchain_bin_dirs(&root), names) {
            return Some(p);
        }
    }
    find_in_path(names)
}

/// Locates `cmake` inside Mistel's managed toolchain root first, then PATH or standard locations.
pub fn find_cmake_bin(cfg: &RecompEnvConfig) -> Option<PathBuf> {
    let names = if cfg!(windows) { &["cmake.exe"][..] } else { &["cmake"][..] };
    if let Some(root) = resolve_toolchain_root(cfg) {
        if let Some(p) = find_in_dirs(&managed_toolchain_bin_dirs(&root), names) {
            return Some(p);
        }
    }
    if let Some(p) = find_in_path(names) {
        return Some(p);
    }
    if cfg!(windows) {
        if let Ok(root) = std::env::var("MSYS2_ROOT") {
            let p = PathBuf::from(root.trim()).join("ucrt64").join("bin").join("cmake.exe");
            if p.is_file() {
                return Some(p);
            }
        }
        for candidate in [
            "C:\\msys64\\ucrt64\\bin\\cmake.exe",
            "D:\\msys64\\ucrt64\\bin\\cmake.exe",
            "C:\\Program Files\\CMake\\bin\\cmake.exe",
        ] {
            let p = PathBuf::from(candidate);
            if p.is_file() {
                return Some(p);
            }
        }
    }
    None
}

/// Locates GCC (`x86_64-w64-mingw32-gcc.exe` / `gcc.exe` on Windows) inside Mistel's managed toolchain root first.
pub fn find_gcc_bin(cfg: &RecompEnvConfig) -> Option<PathBuf> {
    if let Some(root) = resolve_toolchain_root(cfg) {
        let names =
            if cfg!(windows) { &["x86_64-w64-mingw32-gcc.exe", "gcc.exe"][..] } else { &["gcc", "cc", "clang"][..] };
        if let Some(p) = find_in_dirs(&managed_toolchain_bin_dirs(&root), names) {
            return Some(p);
        }
    }
    if cfg!(windows) {
        if let Ok(prefix) = std::env::var("MINGW_PREFIX") {
            let p = PathBuf::from(prefix.trim()).join("bin").join("gcc.exe");
            if p.is_file() {
                return Some(p);
            }
        }
        if let Ok(root) = std::env::var("MSYS2_ROOT") {
            let p = PathBuf::from(root.trim()).join("ucrt64").join("bin").join("gcc.exe");
            if p.is_file() {
                return Some(p);
            }
        }
        for candidate in ["C:\\msys64\\ucrt64\\bin\\gcc.exe", "D:\\msys64\\ucrt64\\bin\\gcc.exe"] {
            let p = PathBuf::from(candidate);
            if p.is_file() {
                return Some(p);
            }
        }
        find_in_path(&["x86_64-w64-mingw32-gcc.exe", "gcc.exe"])
    } else {
        find_in_path(&["gcc", "cc", "clang"])
    }
}

/// Locates `ninja` inside Mistel's managed toolchain root first, then PATH.
pub fn find_ninja_bin(cfg: &RecompEnvConfig) -> Option<PathBuf> {
    let names = if cfg!(windows) { &["ninja.exe"][..] } else { &["ninja"][..] };
    if let Some(root) = resolve_toolchain_root(cfg) {
        if let Some(p) = find_in_dirs(&managed_toolchain_bin_dirs(&root), names) {
            return Some(p);
        }
    }
    find_in_path(names)
}

fn find_managed_static_zlib(cfg: &RecompEnvConfig) -> Option<(PathBuf, PathBuf)> {
    let root = resolve_toolchain_root(cfg)?;
    let lib = root.join("zlib").join("lib").join("libzlibstatic.a");
    let inc = root.join("zlib").join("include");
    if lib.is_file() && inc.join("zlib.h").is_file() {
        Some((lib, inc))
    } else {
        None
    }
}

fn cmake_path_arg(path: &Path) -> String {
    if cfg!(windows) {
        path.display().to_string().replace('\\', "/")
    } else {
        path.display().to_string()
    }
}

fn merged_path_env(extra_dirs: &[&Path]) -> Option<String> {
    let mut dirs: Vec<PathBuf> = extra_dirs.iter().map(|p| p.to_path_buf()).collect();
    if let Some(existing) = std::env::var_os("PATH") {
        dirs.extend(std::env::split_paths(&existing));
    }
    std::env::join_paths(dirs).ok().map(|s| s.to_string_lossy().into_owned())
}

fn build_importer_with_tools(
    cfg: &RecompEnvConfig,
    opts: &RecompBuildImporterOptions,
    runner: &dyn RecompRunner,
    cmake: Option<PathBuf>,
    gcc: Option<PathBuf>,
    ninja: Option<PathBuf>,
) -> Result<RecompBuildImporterReport> {
    let repo = resolve_repo(cfg)
        .ok_or_else(|| Error::coded("recomp.engine_missing", "Target engine repository is not connected yet."))?;
    let src_dir = resolve_importer_src_dir(&repo).ok_or_else(|| {
        Error::Value(format!(
            "Missing importer CMakeLists.txt under {} (checked engine/peanuts/import and dm/peanuts/import)",
            repo.display()
        ))
    })?;

    let build_dir = opts.build_dir.clone().unwrap_or_else(|| default_importer_build_dir(&repo));
    let generator = if ninja.is_some() {
        Some("Ninja".to_string())
    } else if cfg!(windows) {
        Some("MinGW Makefiles".to_string())
    } else {
        None
    };
    let mut warnings = Vec::new();
    let mut notes = Vec::new();

    if !opts.dry_run {
        if cmake.is_none() {
            return Err(Error::coded(
                "recomp.toolchain_missing",
                "cmake was not found; install Mistel's managed build tools or CMake 3.22+.",
            ));
        }
        if gcc.is_none() {
            return Err(Error::coded(
                "recomp.toolchain_missing",
                if cfg!(windows) {
                    "MinGW-w64 gcc was not found; install Mistel's managed build tools automatically."
                } else {
                    "No C compiler (gcc/cc/clang) was found; install Mistel's managed build tools."
                },
            ));
        }
    } else {
        if cmake.is_none() {
            warnings.push("cmake not found; install Mistel's managed build tools before running live build.".into());
        }
        if gcc.is_none() {
            warnings
                .push("C compiler not found; install Mistel's managed build tools before running live build.".into());
        }
    }

    let cmake_prog = cmake.unwrap_or_else(|| PathBuf::from(if cfg!(windows) { "cmake.exe" } else { "cmake" }));
    let mut cfg_args = Vec::new();
    if let Some(ref gen) = generator {
        cfg_args.push("-G".into());
        cfg_args.push(gen.clone());
    }
    if let Some(ref g) = gcc {
        cfg_args.push(format!("-DCMAKE_C_COMPILER={}", cmake_path_arg(g)));
        if generator.as_deref() == Some("Ninja") {
            if let Some(ref n) = ninja {
                cfg_args.push(format!("-DCMAKE_MAKE_PROGRAM={}", cmake_path_arg(n)));
            }
        } else if cfg!(windows) {
            if let Some(make_bin) = g.parent().map(|d| d.join("mingw32-make.exe")).filter(|m| m.is_file()) {
                cfg_args.push(format!("-DCMAKE_MAKE_PROGRAM={}", cmake_path_arg(&make_bin)));
            }
        }
    }
    if let Some((ref zlib_lib, ref zlib_inc)) = find_managed_static_zlib(cfg) {
        cfg_args.push(format!("-DZLIB_LIBRARY={}", cmake_path_arg(zlib_lib)));
        cfg_args.push(format!("-DZLIB_INCLUDE_DIR={}", cmake_path_arg(zlib_inc)));
    }
    cfg_args.push("-DCMAKE_BUILD_TYPE=Release".into());
    cfg_args.push("-S".into());
    cfg_args.push(src_dir.display().to_string());
    cfg_args.push("-B".into());
    cfg_args.push(build_dir.display().to_string());

    let build_args = vec![
        "--build".into(),
        build_dir.display().to_string(),
        "--target".into(),
        "nximport_cli".into(),
        "--parallel".into(),
    ];

    let planned_commands = vec![format_cmd(&cmake_prog, &cfg_args), format_cmd(&cmake_prog, &build_args)];
    let exe_name = if cfg!(windows) { "nximport_cli.exe" } else { "nximport_cli" };
    let find_built =
        || [build_dir.join(exe_name), build_dir.join("Release").join(exe_name)].into_iter().find(|p| p.is_file());

    if opts.dry_run {
        notes.push("Dry run: planned CMake configure and build for nximport_cli.".into());
        return Ok(RecompBuildImporterReport {
            ok: true,
            dry_run: true,
            generator,
            build_dir: build_dir.display().to_string(),
            binary_path: find_built().map(|p| p.display().to_string()),
            planned_commands,
            notes,
            warnings,
        });
    }

    std::fs::create_dir_all(&build_dir).map_err(|e| io_error(&build_dir, &e))?;
    let mut extra_dirs = Vec::new();
    if let Some(p) = gcc.as_ref().and_then(|g| g.parent()) {
        extra_dirs.push(p);
    }
    if let Some(p) = ninja.as_ref().and_then(|n| n.parent()) {
        if !extra_dirs.contains(&p) {
            extra_dirs.push(p);
        }
    }
    if let Some(p) = cmake_prog.parent().filter(|p| !p.as_os_str().is_empty()) {
        if !extra_dirs.contains(&p) {
            extra_dirs.push(p);
        }
    }
    let path_override = merged_path_env(&extra_dirs);
    let env_vec: Vec<(&str, &str)> = path_override.as_deref().map(|p| vec![("PATH", p)]).unwrap_or_default();

    let cfg_res = runner.run(&cmake_prog, &cfg_args, Some(&repo), &env_vec)?;
    if cfg_res.status != 0 {
        return Err(Error::Value(format!(
            "CMake configure failed (exit {}): {}",
            cfg_res.status,
            cfg_res.stderr.trim()
        )));
    }
    if !cfg_res.stderr.trim().is_empty() {
        for line in cfg_res.stderr.lines().map(str::trim).filter(|l| !l.is_empty()) {
            warnings.push(line.to_string());
        }
    }

    let bld_res = runner.run(&cmake_prog, &build_args, Some(&repo), &env_vec)?;
    if bld_res.status != 0 {
        return Err(Error::Value(format!("CMake build failed (exit {}): {}", bld_res.status, bld_res.stderr.trim())));
    }

    let binary_path = find_built().map(|p| p.display().to_string());
    if let Some(ref bin) = binary_path {
        notes.push(format!("Built nximport_cli at {bin}"));
    } else {
        warnings.push(format!("CMake build finished but {exe_name} was not found in {}", build_dir.display()));
    }

    Ok(RecompBuildImporterReport {
        ok: true,
        dry_run: false,
        generator,
        build_dir: build_dir.display().to_string(),
        binary_path,
        planned_commands,
        notes,
        warnings,
    })
}

/// Plans or runs a CMake build of `engine/peanuts/import` (or `dm/peanuts/import`) into `build_dir`
/// (default `<peanuts_repo>/.build/nximport` for restructured repos or `<peanuts_repo>/peanuts/.build/nximport` for legacy).
pub fn recomp_build_importer(
    cfg: &RecompEnvConfig,
    opts: &RecompBuildImporterOptions,
    runner: &dyn RecompRunner,
) -> Result<RecompBuildImporterReport> {
    build_importer_with_tools(cfg, opts, runner, find_cmake_bin(cfg), find_gcc_bin(cfg), find_ninja_bin(cfg))
}

struct TempDirGuard(PathBuf, Option<PathBuf>);

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
        if let Some(ref parent) = self.1 {
            let _ = std::fs::remove_dir(parent);
        }
    }
}

fn resolve_dump_parent_and_main(dir: &Path, label: &str) -> Result<(PathBuf, PathBuf)> {
    let nested_exefs = dir.join("exefs");
    if nested_exefs.join("main").is_file() {
        return Ok((dir.to_path_buf(), nested_exefs.join("main")));
    }
    if dir.join("main").is_file() {
        let parent = if dir.file_name().is_some_and(|n| n.eq_ignore_ascii_case("exefs")) {
            dir.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(dir).to_path_buf()
        } else {
            dir.to_path_buf()
        };
        return Ok((parent, dir.join("main")));
    }
    Err(Error::Value(format!("Missing ExeFS main NSO under {label}: {}", dir.display())))
}

fn parse_hex_u64(s: &str) -> Option<u64> {
    let clean = s.trim();
    let hex = clean.strip_prefix("0x").or_else(|| clean.strip_prefix("0X"))?;
    if hex.is_empty() {
        return None;
    }
    u64::from_str_radix(hex, 16).ok()
}

#[derive(Debug, Clone)]
struct ParsedFnmapLine {
    new_offset: Option<u64>,
    method: String,
    detail: String,
    flagged_red: bool,
}

fn parse_nso_fnmap_stdout(stdout: &str) -> BTreeMap<u64, ParsedFnmapLine> {
    let mut map = BTreeMap::new();
    for raw in stdout.lines() {
        let line = raw.trim();
        if line.is_empty() {
            continue;
        }
        let (flagged_red, body) = match line.strip_prefix("[RED]") {
            Some(rest) => (true, rest.trim()),
            None => (false, line),
        };
        let arrow = match (body.find('\u{2192}'), body.find("->")) {
            (Some(a), Some(b)) => {
                if a <= b {
                    Some((a, '\u{2192}'.len_utf8()))
                } else {
                    Some((b, 2))
                }
            }
            (Some(a), None) => Some((a, '\u{2192}'.len_utf8())),
            (None, Some(b)) => Some((b, 2)),
            (None, None) => None,
        };
        if let Some((idx, arrow_len)) = arrow {
            let lhs = body[..idx].trim();
            if let Some(old_off) = parse_hex_u64(lhs) {
                let rhs = body[idx + arrow_len..].trim();
                let mut parts = rhs.splitn(2, char::is_whitespace);
                let new_tok = parts.next().unwrap_or("");
                let rest = parts.next().unwrap_or("").trim();
                if let Some(new_off) = parse_hex_u64(new_tok) {
                    let method = classify_fnmap_method(rest, flagged_red);
                    map.insert(
                        old_off,
                        ParsedFnmapLine { new_offset: Some(new_off), method, detail: body.to_string(), flagged_red },
                    );
                    continue;
                }
            }
        }
        if let Some((lhs, rhs)) = body.split_once(':') {
            if let Some(old_off) = parse_hex_u64(lhs.trim()) {
                map.insert(
                    old_off,
                    ParsedFnmapLine {
                        new_offset: None,
                        method: "unmatched".into(),
                        detail: rhs.trim().to_string(),
                        flagged_red: true,
                    },
                );
            }
        }
    }
    map
}

fn classify_fnmap_method(rest: &str, flagged_red: bool) -> String {
    let lower = rest.to_ascii_lowercase();
    if lower.starts_with("code") {
        let after = lower.strip_prefix("code").unwrap_or("").trim();
        if after.starts_with("exact") {
            return if flagged_red { "exact_changed".into() } else { "exact".into() };
        }
        if after.starts_with("near") {
            return if flagged_red { "near_changed".into() } else { "near".into() };
        }
        return if flagged_red { "code_changed".into() } else { "code".into() };
    }
    if lower.starts_with("data") {
        return if flagged_red { "data_disagree".into() } else { "data".into() };
    }
    if flagged_red {
        "changed".into()
    } else {
        "mapped".into()
    }
}

/// Ports `profile/patches.toml` offset sites across two ExeFS builds using `nso.py` and `nso_fnmap.py`,
/// verifies all patch rules against the new build, and generates a `[builds."<ver>"]` TOML snippet.
pub fn recomp_port_update(
    cfg: &RecompEnvConfig,
    opts: &RecompPortUpdateOptions,
    runner: &dyn RecompRunner,
) -> Result<RecompPortUpdateReport> {
    static TMP_SEQ: AtomicUsize = AtomicUsize::new(0);

    let _project = load_project(&opts.project_dir)?;
    let (_old_parent, old_main) = resolve_dump_parent_and_main(&opts.old_exefs_dir, "old_exefs_dir")?;
    let (new_parent, new_main) = resolve_dump_parent_and_main(&opts.new_exefs_dir, "new_exefs_dir")?;

    let old_dump = inspect_dump(&opts.old_exefs_dir)?;
    let new_dump = inspect_dump(&opts.new_exefs_dir)?;
    let old_build_id_16 = old_dump.main_build_id_16.clone();
    let new_build_id_16 = new_dump.main_build_id_16.clone();

    let mut warnings = Vec::new();
    if old_build_id_16.is_none() {
        warnings.push("Could not read NSO0 Build ID from old ExeFS main.".into());
    }
    if new_build_id_16.is_none() {
        warnings.push("Could not read NSO0 Build ID from new ExeFS main.".into());
    }

    let ver = opts.version_label.as_deref().map(str::trim).filter(|s| !s.is_empty()).unwrap_or("next");
    let main_id = new_build_id_16.as_deref().unwrap_or("<NEW_BUILD_ID_16>");
    let build_toml_snippet = format!(
        "[builds.{}]\nmain = {}\nstatus = \"untested\"\nshaders = \"base\"\n",
        toml_string(ver),
        toml_string(main_id),
    );

    let patches_path = opts.project_dir.join("profile").join("patches.toml");
    struct OffsetSite {
        id: String,
        kind: String,
        module: String,
        offset: u64,
    }
    let mut offset_sites = Vec::new();
    if patches_path.is_file() {
        let bytes = read(&patches_path)?;
        match parse_patches(&bytes) {
            Ok(parsed) => {
                for (idx, op) in parsed.ops.iter().enumerate() {
                    if let Some(PatchSite::Offset(off)) = op.site {
                        let id = op.id.clone().unwrap_or_else(|| format!("op#{idx}"));
                        offset_sites.push(OffsetSite { id, kind: "op".into(), module: op.module.clone(), offset: off });
                    }
                }
                for (idx, cut) in parsed.raw_cuts.iter().enumerate() {
                    if let PatchSite::Offset(off) = cut.site {
                        let id = cut.id.clone().unwrap_or_else(|| format!("raw_cut#{idx}"));
                        offset_sites.push(OffsetSite {
                            id,
                            kind: "raw_cut".into(),
                            module: cut.module.clone(),
                            offset: off,
                        });
                    }
                }
            }
            Err(e) => {
                warnings.push(format!("Could not parse profile/patches.toml ({e}); skipping offset porting."));
            }
        }
    }

    let mut main_offsets = Vec::new();
    for entry in &offset_sites {
        if entry.module == "main" {
            if !main_offsets.contains(&entry.offset) {
                main_offsets.push(entry.offset);
            }
        } else {
            warnings.push(format!(
                "Patch {} targets module {}; nso_fnmap.py maps main offsets only.",
                entry.id, entry.module
            ));
        }
    }

    let mut planned_commands = Vec::new();
    let mut ported_items = Vec::new();

    if !main_offsets.is_empty() {
        let repo = resolve_repo(cfg)
            .ok_or_else(|| Error::coded("recomp.engine_missing", "Target engine repository is not connected yet."))?;
        let python = resolve_python(cfg)
            .ok_or_else(|| Error::coded("recomp.python_missing", "Python runtime is not installed yet."))?;
        let nso_py = resolve_repo_tool(&repo, "nso.py")
            .ok_or_else(|| Error::Value(format!("Missing porting tool nso.py under {}", repo.display())))?;
        let fnmap_py = resolve_repo_tool(&repo, "nso_fnmap.py")
            .ok_or_else(|| Error::Value(format!("Missing porting tool nso_fnmap.py under {}", repo.display())))?;

        let tmp_base = opts.project_dir.parent().unwrap_or(&opts.project_dir).join(".recomp-port-tmp");
        let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let tmp_run = tmp_base.join(format!("run-{}-{seq}", std::process::id()));
        let old_bin = tmp_run.join("old.main.orig.bin");
        let new_bin = tmp_run.join("new.main.orig.bin");

        let args_nso_old =
            vec![nso_py.display().to_string(), old_main.display().to_string(), old_bin.display().to_string()];
        let args_nso_new =
            vec![nso_py.display().to_string(), new_main.display().to_string(), new_bin.display().to_string()];
        let mut args_fnmap =
            vec![fnmap_py.display().to_string(), old_bin.display().to_string(), new_bin.display().to_string()];
        for off in &main_offsets {
            args_fnmap.push(format!("0x{off:x}"));
        }

        planned_commands.push(format_cmd(&python, &args_nso_old));
        planned_commands.push(format_cmd(&python, &args_nso_new));
        planned_commands.push(format_cmd(&python, &args_fnmap));

        if opts.dry_run {
            for entry in offset_sites {
                if entry.module != "main" {
                    ported_items.push(PortedOffsetItem {
                        id: entry.id,
                        kind: entry.kind,
                        old_offset: entry.offset,
                        new_offset: None,
                        method: "skipped_module".into(),
                        detail: format!("Module {} is not main.", entry.module),
                    });
                } else {
                    ported_items.push(PortedOffsetItem {
                        id: entry.id,
                        kind: entry.kind,
                        old_offset: entry.offset,
                        new_offset: None,
                        method: "planned".into(),
                        detail: format!("Planned nso_fnmap mapping for 0x{:X}.", entry.offset),
                    });
                }
            }
        } else {
            std::fs::create_dir_all(&tmp_run).map_err(|e| io_error(&tmp_run, &e))?;
            let _guard = TempDirGuard(tmp_run.clone(), Some(tmp_base));

            let r_old = runner.run(&python, &args_nso_old, Some(&repo), &[])?;
            if r_old.status != 0 {
                return Err(Error::Value(format!(
                    "nso.py failed on old main (exit {}): {}",
                    r_old.status,
                    r_old.stderr.trim()
                )));
            }
            let r_new = runner.run(&python, &args_nso_new, Some(&repo), &[])?;
            if r_new.status != 0 {
                return Err(Error::Value(format!(
                    "nso.py failed on new main (exit {}): {}",
                    r_new.status,
                    r_new.stderr.trim()
                )));
            }
            let r_map = runner.run(&python, &args_fnmap, Some(&repo), &[])?;
            if r_map.status != 0 {
                return Err(Error::Value(format!(
                    "nso_fnmap.py failed (exit {}): {}",
                    r_map.status,
                    r_map.stderr.trim()
                )));
            }
            if !r_map.stderr.trim().is_empty() {
                for line in r_map.stderr.lines().map(str::trim).filter(|l| !l.is_empty()) {
                    warnings.push(line.to_string());
                }
            }

            let parsed = parse_nso_fnmap_stdout(&r_map.stdout);
            for entry in offset_sites {
                if entry.module != "main" {
                    ported_items.push(PortedOffsetItem {
                        id: entry.id,
                        kind: entry.kind,
                        old_offset: entry.offset,
                        new_offset: None,
                        method: "skipped_module".into(),
                        detail: format!("Module {} is not main.", entry.module),
                    });
                    continue;
                }
                if let Some(hit) = parsed.get(&entry.offset) {
                    if hit.flagged_red || hit.new_offset.is_none() {
                        warnings.push(format!(
                            "Offset 0x{:X} ({}) flagged by nso_fnmap: {}",
                            entry.offset, entry.id, hit.detail
                        ));
                    }
                    ported_items.push(PortedOffsetItem {
                        id: entry.id,
                        kind: entry.kind,
                        old_offset: entry.offset,
                        new_offset: hit.new_offset,
                        method: hit.method.clone(),
                        detail: hit.detail.clone(),
                    });
                } else {
                    warnings.push(format!(
                        "No mapping line returned by nso_fnmap for 0x{:X} ({}).",
                        entry.offset, entry.id
                    ));
                    ported_items.push(PortedOffsetItem {
                        id: entry.id,
                        kind: entry.kind,
                        old_offset: entry.offset,
                        new_offset: None,
                        method: "unmatched".into(),
                        detail: "No mapping line returned by nso_fnmap.py.".into(),
                    });
                }
            }
        }
    }

    let patches_after = load_and_check_patches(&opts.project_dir, Some(&new_parent))?;
    if !opts.dry_run && patches_after.failed_count > 0 {
        warnings.push(format!(
            "{} patch rule(s) failed expect check against new build; update offsets in profile/patches.toml.",
            patches_after.failed_count
        ));
    }

    Ok(RecompPortUpdateReport {
        ok: true,
        dry_run: opts.dry_run,
        old_build_id_16,
        new_build_id_16,
        ported_items,
        patches_after,
        build_toml_snippet,
        planned_commands,
        warnings,
    })
}

/// Runs or plans `peanuts_build.py` (.nsp/.xci/update/.nup -> Android pack).
pub fn recomp_pack(
    cfg: &RecompEnvConfig,
    opts: &RecompPackOptions,
    runner: &dyn RecompRunner,
) -> Result<RecompPackReport> {
    if opts.inputs.is_empty() {
        return Err(Error::Value("Provide game .nsp/.xci files, a .nup file, or a dump directory.".into()));
    }
    let repo = resolve_repo(cfg)
        .ok_or_else(|| Error::coded("recomp.engine_missing", "Target engine repository is not connected yet."))?;
    let python = resolve_python(cfg)
        .ok_or_else(|| Error::coded("recomp.python_missing", "Python runtime is not installed yet."))?;
    let build_py = resolve_repo_tool(&repo, "peanuts_build.py")
        .ok_or_else(|| Error::Value(format!("Missing peanuts_build.py under {}", repo.display())))?;

    let mut args = vec![build_py.display().to_string()];
    for p in &opts.inputs {
        if !p.exists() {
            return Err(Error::Value(format!("Input path does not exist: {}", p.display())));
        }
        args.push(p.display().to_string());
    }
    if let Some(k) = resolve_prod_keys(cfg) {
        args.push("--keys".into());
        args.push(k.display().to_string());
    }
    if let Some(nx) = resolve_nximport_cli(cfg, Some(&repo)) {
        args.push("--importer".into());
        args.push(nx.display().to_string());
    }
    if let Some(ref out_nup) = opts.nup_out {
        args.push("--nup".into());
        args.push(out_nup.display().to_string());
    }
    if let Some(ver) = opts.update_version {
        args.push("--update".into());
        args.push(ver.to_string());
    }
    if opts.any_version {
        args.push("--any-version".into());
    }
    if opts.dry_run {
        args.push("--dry-run".into());
    }
    if opts.code_only {
        args.push("--".into());
        args.push("--code-only".into());
    }

    let planned_commands = vec![format_cmd(&python, &args)];
    if opts.dry_run {
        return Ok(RecompPackReport {
            ok: true,
            dry_run: true,
            exit_code: 0,
            pack_path: None,
            planned_commands,
            red_lines: Vec::new(),
            log_tail: Vec::new(),
        });
    }

    let out = runner.run(&python, &args, Some(&repo), &[])?;
    let combined = format!("{}\n{}", out.stdout, out.stderr);
    let mut pack_path = None;
    let mut red_lines = Vec::new();
    let mut all_lines = Vec::new();
    for raw in combined.lines() {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        all_lines.push(trimmed.to_string());
        if trimmed.contains("[RED]") {
            red_lines.push(trimmed.to_string());
        }
        if let Some(rest) = trimmed.strip_prefix("done: ") {
            let p = rest.strip_prefix("the modules in ").unwrap_or(rest);
            if let Some(idx) = p.rfind(" (") {
                pack_path = Some(p[..idx].trim().to_string());
            } else {
                pack_path = Some(p.trim().to_string());
            }
        }
    }
    let tail_start = all_lines.len().saturating_sub(30);
    let log_tail = all_lines[tail_start..].to_vec();

    Ok(RecompPackReport {
        ok: out.status == 0 && red_lines.is_empty(),
        dry_run: false,
        exit_code: out.status,
        pack_path,
        planned_commands,
        red_lines,
        log_tail,
    })
}

/// Runs `log_digest.py --json` and maps verdict, crashes, and symptoms to concrete agent actions.
pub fn recomp_diagnose(
    cfg: &RecompEnvConfig,
    opts: &RecompDiagnoseOptions,
    runner: &dyn RecompRunner,
) -> Result<RecompDiagnoseReport> {
    if !opts.log_path.exists() {
        return Err(Error::Value(format!("Log path does not exist: {}", opts.log_path.display())));
    }
    let repo = resolve_repo(cfg)
        .ok_or_else(|| Error::coded("recomp.engine_missing", "Target engine repository is not connected yet."))?;
    let python = resolve_python(cfg)
        .ok_or_else(|| Error::coded("recomp.python_missing", "Python runtime is not installed yet."))?;
    let digest_py = resolve_repo_tool(&repo, "log_digest.py")
        .ok_or_else(|| Error::Value(format!("Missing log_digest.py under {}", repo.display())))?;
    let layout = detect_repo_layout(&repo);

    let mut args = vec![
        digest_py.display().to_string(),
        opts.log_path.display().to_string(),
        "--json".into(),
        "--tail".into(),
        opts.tail_lines.to_string(),
    ];
    if let Some(ref lc) = opts.logcat_path {
        args.push("--logcat".into());
        args.push(lc.display().to_string());
    }
    if let Some(ref ex) = opts.exit_info_path {
        args.push("--exit".into());
        args.push(ex.display().to_string());
    }

    let res = runner.run(&python, &args, Some(&repo), &[])?;
    if res.status != 0 {
        return Err(Error::Value(format!("log_digest.py failed (exit {}): {}", res.status, res.stderr.trim())));
    }
    let digest: Value = serde_json::from_str(&res.stdout)
        .map_err(|e| Error::Value(format!("Failed to parse log_digest JSON output: {e}")))?;
    Ok(summarize_log_digest(digest, layout))
}

fn summarize_log_digest(digest: Value, layout: PeanutsRepoLayout) -> RecompDiagnoseReport {
    let stage = digest.get("stage");
    let stage_number = stage.and_then(|s| s.get("number")).and_then(Value::as_u64).map(|n| n as u32);
    let stage_name = stage.and_then(|s| s.get("name")).and_then(Value::as_str).map(str::to_string);

    let verdict = digest.get("verdict");
    let verdict_kind = verdict.and_then(|v| v.get("kind")).and_then(Value::as_str).unwrap_or("unknown").to_string();
    let verdict_label = verdict.and_then(|v| v.get("label")).and_then(Value::as_str).unwrap_or("unknown").to_string();
    let verdict_sentence = verdict.and_then(|v| v.get("sentence")).and_then(Value::as_str).map(str::to_string);
    let verdict_rule = verdict.and_then(|v| v.get("rule")).and_then(Value::as_str).map(str::to_string);
    let verdict_cause = verdict.and_then(|v| v.get("cause")).and_then(Value::as_str).map(str::to_string);
    let verdict_doc = verdict.and_then(|v| v.get("doc")).and_then(Value::as_str).map(str::to_string);

    let crash = digest.get("crash");
    let crash_text = crash.and_then(|c| c.get("text")).and_then(Value::as_str).map(str::to_string);
    let first_game_frame = crash.and_then(|c| c.get("first_game_frame")).and_then(Value::as_str).map(str::to_string);

    let symptoms: Vec<String> = digest
        .get("symptoms")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(|item| {
                    let h = item.get("heading")?.as_str()?;
                    let doc = item.get("doc").and_then(Value::as_str);
                    Some(match doc {
                        Some(d) => format!("{h} ({d})"),
                        None => h.to_string(),
                    })
                })
                .collect()
        })
        .unwrap_or_default();

    let error_group_count =
        digest.get("errors").and_then(|e| e.get("groups")).and_then(Value::as_array).map(|a| a.len()).unwrap_or(0);

    let mut recommended_actions = Vec::new();
    let lower_crash = crash_text.as_deref().unwrap_or("").to_ascii_lowercase();
    let lower_cause = verdict_cause.as_deref().unwrap_or("").to_ascii_lowercase();

    if lower_crash.contains("initialize") || lower_crash.contains("svc") || lower_cause.contains("svc") {
        recommended_actions.push(DiagnoseAction {
            area: host_dir_label(layout).into(),
            action: "Add missing HLE service hook or SVC handler".into(),
            reason: "Crash or fatal line points to an unhandled Horizon service or SVC call.".into(),
        });
    }
    if verdict_kind == "driver_lost" || lower_cause.contains("shader") || lower_cause.contains("vulkan") {
        recommended_actions.push(DiagnoseAction {
            area: "profile/runtime.toml & shaders".into(),
            action: "Check driver_overrides / engine_baseline and verify all shader containers split".into(),
            reason: "GPU driver reset or shader issue reported in verdict.".into(),
        });
    }
    if verdict_kind == "out_of_memory" {
        recommended_actions.push(DiagnoseAction {
            area: "profile/runtime.toml [memory]".into(),
            action: "Tune app_pool_bytes / heap_size_bytes or tex_residency policy".into(),
            reason: "Run terminated from guest pool exhaustion or Android low-memory killer.".into(),
        });
    }
    if let Some(ref doc) = verdict_doc {
        recommended_actions.push(DiagnoseAction {
            area: "peanuts-docs".into(),
            action: format!("Inspect {doc}"),
            reason: "Matched deterministic log rule documentation reference.".into(),
        });
    }
    if recommended_actions.is_empty() && verdict_kind != "normal_exit" && verdict_kind != "stopped" {
        recommended_actions.push(DiagnoseAction {
            area: "05-debugging".into(),
            action: "Inspect first error group or game frame offset with sdis.py / patches.toml".into(),
            reason: format!("Run ended with verdict {verdict_kind}."),
        });
    }

    let ok = matches!(verdict_kind.as_str(), "normal_exit" | "stopped");
    RecompDiagnoseReport {
        ok,
        stage_number,
        stage_name,
        verdict_kind,
        verdict_label,
        verdict_sentence,
        verdict_rule,
        verdict_cause,
        verdict_doc,
        crash_text,
        first_game_frame,
        symptoms,
        error_group_count,
        recommended_actions,
        digest,
    }
}

fn find_nup_in_dir(dir: &Path) -> Option<PathBuf> {
    let entries = std::fs::read_dir(dir).ok()?;
    for entry in entries.flatten() {
        let p = entry.path();
        if p.is_file() && p.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("nup")) {
            return Some(p);
        }
    }
    None
}

fn find_pack_tsv_under(dir: &Path) -> Option<PathBuf> {
    if dir.join("pack.tsv").is_file() {
        return Some(dir.join("pack.tsv"));
    }
    if dir.join("android-pack").join("pack.tsv").is_file() {
        return Some(dir.join("android-pack").join("pack.tsv"));
    }
    let entries = std::fs::read_dir(dir).ok()?;
    for entry in entries.flatten() {
        let p = entry.path();
        if p.is_dir() {
            let direct = p.join("pack.tsv");
            if direct.is_file() {
                return Some(direct);
            }
            let ap = p.join("android-pack").join("pack.tsv");
            if ap.is_file() {
                return Some(ap);
            }
        }
    }
    None
}

/// Evaluates all 7 stages from local disk state so agents and developers know the exact next step ("the rope").
pub fn recomp_next(cfg: &RecompEnvConfig, project_dir: Option<&Path>, work_dir: Option<&Path>) -> RecompGuideReport {
    let doctor = recomp_doctor(cfg);
    let env_ready = doctor.ready_for_ingest && doctor.ready_for_pack;

    let has_nup = work_dir.and_then(find_nup_in_dir).is_some();
    let has_exefs = work_dir.is_some_and(|w| w.join("exefs").join("main").is_file());
    let ingest_done = has_nup && has_exefs;

    let has_survey = work_dir.is_some_and(|w| w.join("survey-summary.json").is_file());
    let has_pack = work_dir.and_then(find_pack_tsv_under).is_some();

    let proj_ok = project_dir.is_some_and(|p| load_project(p).is_ok());
    let has_runtime = project_dir.is_some_and(|p| p.join("profile").join("runtime.toml").is_file());
    let has_patches = project_dir.is_some_and(|p| p.join("profile").join("patches.toml").is_file());
    let has_compat = project_dir.is_some_and(|p| p.join("compat.toml").is_file());
    let has_smoke_logs = work_dir.is_some_and(|w| w.join("logs").is_dir() || w.join("latest.log").is_file());

    let work_arg = work_dir.map(|w| w.display().to_string()).unwrap_or_else(|| "<work-dir>".into());
    let proj_arg = project_dir.map(|p| p.display().to_string()).unwrap_or_else(|| "<project-dir>".into());

    let stages_spec = [
        (
            "01_env",
            "Configure local keys, target engine, and toolchain",
            env_ready,
            if env_ready {
                "Target engine repo, prod.keys, nximport_cli, and Python tools ready.".into()
            } else {
                "Connect engine and set prod.keys in Settings -> Engines and keys (or run `mistel-cli recomp connect-engine peanuts`).".into()
            },
            "mistel-cli recomp doctor --json".into(),
            "recomp.doctor",
        ),
        (
            "02_ingest",
            "Ingest base .nsp/.xci + updates into .nup and ExeFS",
            ingest_done,
            if ingest_done {
                "Work directory has .nup container and extracted ExeFS modules.".into()
            } else {
                "Probe base + update .nsp files and ingest into <work-dir>.".into()
            },
            format!("mistel-cli recomp ingest <base.nsp> [update.nsp] --out {}", quote_arg(&work_arg)),
            "recomp.ingest",
        ),
        (
            "03_survey",
            "Survey SVCs, SDK symbols, and graphics loader",
            has_survey,
            if has_survey {
                "Saved survey-summary.json with insn_census, nso_syms, and loader_census.".into()
            } else {
                "Run insn_census, nso_syms, and loader_census on extracted ExeFS.".into()
            },
            format!("mistel-cli recomp survey {}", quote_arg(&work_arg)),
            "recomp.survey",
        ),
        (
            "04_pack",
            "Build rewritten code and Vulkan shader library",
            has_pack,
            if has_pack {
                "Generated pack.tsv output from peanuts_build.py.".into()
            } else {
                "Pack base/update inputs via peanuts_build.py to produce android-pack.".into()
            },
            "mistel-cli recomp pack <inputs...> --dry-run".to_string(),
            "recomp.pack",
        ),
        (
            "05_device_run",
            "Boot on test device (dev.nxnative.android.test.peanuts) with DM_SAVE isolation",
            has_compat || has_smoke_logs,
            if has_compat || has_smoke_logs {
                "Recorded device run evidence or log folder.".into()
            } else {
                "Run smoke on test build to capture FPS, thermals, RAM drift, and run log.".into()
            },
            "mistel-cli lab smoke --target android-adb:<serial>:dev.nxnative.android.test.peanuts --title <tid> --dry-run".into(),
            "lab.run_smoke",
        ),
        (
            "06_diagnose",
            "Analyze run log and refine runtime.toml / patches.toml",
            has_runtime || has_patches,
            if has_runtime || has_patches {
                "Kit project includes typed runtime policy or patch-ops/1 rules.".into()
            } else {
                "Run log_digest via `recomp diagnose` and author runtime.toml / patches.toml.".into()
            },
            "mistel-cli recomp diagnose <run.log> --json".to_string(),
            "recomp.diagnose",
        ),
        (
            "07_export_pnk",
            "Export clean zero-game-data .pnk kit",
            proj_ok && ingest_done && (has_runtime || has_patches),
            if proj_ok {
                "Export and verify shareable .pnk (and sign in Mistel Studio when ready).".into()
            } else {
                "Initialize kit project (`mistel-cli init`) from extracted ExeFS/dump and export .pnk.".into()
            },
            format!("mistel-cli export peanuts {} -o kit.pnk", quote_arg(&proj_arg)),
            "kit.export",
        ),
    ];

    let mut stages = Vec::with_capacity(stages_spec.len());
    let mut picked_current = false;
    let mut current_stage = "07_export_pnk".to_string();
    let mut next_command = format!("mistel-cli export peanuts {} -o kit.pnk", quote_arg(&proj_arg));
    let mut next_mcp_tool = "kit.export".to_string();

    for (id, title, done, detail, cmd, mcp) in stages_spec {
        let status = if done {
            "done"
        } else if !picked_current {
            picked_current = true;
            current_stage = id.to_string();
            next_command = cmd.clone();
            next_mcp_tool = mcp.to_string();
            "current"
        } else {
            "pending"
        };
        stages.push(RecompStageState {
            id: id.to_string(),
            title: title.to_string(),
            status: status.to_string(),
            detail,
            command_hint: cmd,
        });
    }

    RecompGuideReport { current_stage, next_command, next_mcp_tool, stages }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::*;

    type ResponderFn = Box<dyn Fn(&Path, &[String]) -> CmdOutput>;

    struct FakeRunner {
        calls: RefCell<Vec<(String, Vec<String>)>>,
        responder: ResponderFn,
    }

    impl RecompRunner for FakeRunner {
        fn run(
            &self,
            program: &Path,
            args: &[String],
            _cwd: Option<&Path>,
            _env: &[(&str, &str)],
        ) -> Result<CmdOutput> {
            self.calls.borrow_mut().push((program.display().to_string(), args.to_vec()));
            Ok((self.responder)(program, args))
        }
    }

    fn temp_dir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("mistel-recomp-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn make_fake_toolchain_for_layout(root: &Path, layout: PeanutsRepoLayout) -> RecompEnvConfig {
        let repo = root.join("peanuts-native");
        let files: &[&str] = match layout {
            PeanutsRepoLayout::Restructured => &[
                "packer/insn_census.py",
                "packer/nso_syms.py",
                "packer/loader_census.py",
                "packer/log_digest.py",
                "packer/nso.py",
                "packer/nso_fnmap.py",
                "packer/shader_split.py",
                "games/profile_guess.py",
                "engine/peanuts/import/CMakeLists.txt",
                "engine/host/hle_svc.c",
                "scripts/peanuts_build.py",
                "scripts/pack_android.py",
            ],
            PeanutsRepoLayout::LegacyDm => &[
                "dm/tools/insn_census.py",
                "dm/tools/nso_syms.py",
                "dm/tools/loader_census.py",
                "dm/tools/log_digest.py",
                "dm/tools/nso.py",
                "dm/tools/nso_fnmap.py",
                "dm/games/profile_guess.py",
                "dm/gfx/tools/shader_split.py",
                "dm/peanuts/import/CMakeLists.txt",
                "dm/host/hle_svc.c",
                "peanuts/scripts/peanuts_build.py",
                "scripts/pack_android.py",
            ],
        };
        for rel in files {
            let p = repo.join(rel);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, b"").unwrap();
        }
        let keys = root.join("secret").join("prod.keys");
        std::fs::create_dir_all(keys.parent().unwrap()).unwrap();
        std::fs::write(&keys, b"header_key = DEADBEEF\n").unwrap();

        let py = root.join(if cfg!(windows) { "python.exe" } else { "python3" });
        std::fs::write(&py, b"").unwrap();
        let nx = root.join(if cfg!(windows) { "nximport_cli.exe" } else { "nximport_cli" });
        std::fs::write(&nx, b"").unwrap();

        let fw = root.join("firmware");
        std::fs::create_dir_all(&fw).unwrap();

        RecompEnvConfig {
            active_engine: Some("peanuts".into()),
            peanuts_repo: Some(repo.display().to_string()),
            prod_keys: Some(keys.display().to_string()),
            firmware: Some(fw.display().to_string()),
            python: Some(py.display().to_string()),
            nximport_cli: Some(nx.display().to_string()),
            work_root: Some(root.join("work").display().to_string()),
            toolchain_dir: None,
            engines: BTreeMap::from([("peanuts".into(), repo.display().to_string())]),
        }
    }

    fn make_fake_toolchain(root: &Path) -> RecompEnvConfig {
        make_fake_toolchain_for_layout(root, PeanutsRepoLayout::LegacyDm)
    }

    #[test]
    fn env_roundtrips_with_lf_and_parses_probe_groups() {
        let root = temp_dir("env");
        let cfg = make_fake_toolchain(&root);
        let saved = save_recomp_env(&root.join("cfg"), &cfg).unwrap();
        assert_eq!(saved, cfg);
        assert!(!std::fs::read(root.join("cfg").join(ENV_FILE)).unwrap().contains(&b'\r'));
        let loaded = load_recomp_env(&root.join("cfg")).unwrap();
        assert_eq!(loaded, cfg);

        let sample = "\
D:\\games\\Base.nsp  (1 title, 0.12s)
  title 0100000000abc000  app 0100000000abc000  kind base  version 0  name \"Example Quest\"  publisher \"Demo\"
D:\\games\\Update_v1.0.4.nsp  (2 titles, 0.15s)
  title 0100000000abc800  app 0100000000abc000  kind update  version 262144  name \"Example Quest\"  publisher \"Demo\"
  title 0100000000abc001  app 0100000000abc000  kind dlc  version 65536  name \"\"  publisher \"\"
";
        let entries = parse_nximport_probe_output(sample);
        assert_eq!(entries.len(), 3);
        let groups = group_probed_titles(entries);
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].app_id, "0100000000ABC000");
        assert!(groups[0].has_base);
        assert_eq!(groups[0].latest_update_version, Some(262144));
        assert_eq!(groups[0].dlc_count, 1);

        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn doctor_ingest_survey_diagnose_and_next_guide_work_end_to_end() {
        let root = temp_dir("flow");
        let cfg = make_fake_toolchain(&root);
        let doc = recomp_doctor(&cfg);
        assert!(doc.ready_for_ingest && doc.ready_for_survey && doc.ready_for_pack && doc.ready_for_diagnose);

        let base_nsp = root.join("Base.nsp");
        let upd_nsp = root.join("Update.nsp");
        std::fs::write(&base_nsp, b"PFS0").unwrap();
        std::fs::write(&upd_nsp, b"PFS0").unwrap();
        let work_dir = root.join("work");

        let runner = FakeRunner {
            calls: RefCell::new(Vec::new()),
            responder: Box::new(|prog, args| {
                let p = prog.display().to_string();
                if p.contains("nximport_cli") {
                    if args.iter().any(|a| a == "probe") {
                        return CmdOutput {
                            status: 0,
                            stdout: "Base.nsp  (1 title, 0.01s)\n  title 0100000000abc000  app 0100000000abc000  kind base  version 0  name \"Demo\"  publisher \"Pub\"\n".into(),
                            stderr: String::new(),
                        };
                    }
                    if args.iter().any(|a| a == "nup") {
                        let out_idx = args.iter().position(|a| a == "nup").unwrap() + 1;
                        std::fs::write(&args[out_idx], b"NUP1").unwrap();
                        return CmdOutput { status: 0, stdout: "ok\n".into(), stderr: String::new() };
                    }
                    if args.iter().any(|a| a == "verify") {
                        return CmdOutput {
                            status: 0,
                            stdout: "       16       0x1000  0  update/262144/exefs/main\n".into(),
                            stderr: String::new(),
                        };
                    }
                    if args.iter().any(|a| a == "cat") {
                        let out_idx = args.iter().position(|a| a == "cat").unwrap() + 3;
                        let mut nso = vec![0u8; 0x100];
                        nso[0..4].copy_from_slice(b"NSO0");
                        nso[0x40..0x50].copy_from_slice(&[0x11; 16]);
                        std::fs::write(&args[out_idx], nso).unwrap();
                        return CmdOutput { status: 0, stdout: String::new(), stderr: String::new() };
                    }
                    return CmdOutput { status: 0, stdout: String::new(), stderr: String::new() };
                }
                if args.iter().any(|a| a.contains("insn_census.py")) {
                    return CmdOutput { status: 0, stdout: "svc: 12\ntpidr_el0: 4\n".into(), stderr: String::new() };
                }
                if args.iter().any(|a| a.contains("log_digest.py")) {
                    return CmdOutput {
                        status: 0,
                        stdout: r#"{"stage":{"number":5,"name":"host"},"verdict":{"kind":"host_fatal","label":"host FATAL","sentence":"Stopped","rule":"sm_abort","cause":"unhooked SVC / nn::sm::Initialize","doc":"docs/agents/symptoms.md"},"crash":{"text":"nn::sm::Initialize abort","first_game_frame":"main+0x1234"},"symptoms":[{"heading":"Missing hook","doc":"docs/agents/symptoms.md"}],"errors":{"groups":[{"count":1}]}}"#.into(),
                        stderr: String::new(),
                    };
                }
                CmdOutput { status: 0, stdout: "ok\n".into(), stderr: String::new() }
            }),
        };

        // Initial rope points to 02_ingest.
        let guide1 = recomp_next(&cfg, None, Some(&work_dir));
        assert_eq!(guide1.current_stage, "02_ingest");

        // Run ingest with firmware fonts.
        let ing = recomp_ingest(
            &cfg,
            &RecompIngestOptions {
                inputs: vec![base_nsp, upd_nsp],
                out_dir: work_dir.clone(),
                base_title_id: None,
                extract_firmware_fonts: true,
                dry_run: false,
            },
            &runner,
        )
        .unwrap();
        assert!(ing.ok);
        assert_eq!(ing.base_title_id.as_deref(), Some("0100000000ABC000"));
        assert_eq!(ing.extracted_modules, vec!["main"]);
        assert!(ing.firmware_fonts_dir.is_some());

        // Rope advances to 03_survey.
        let guide2 = recomp_next(&cfg, None, Some(&work_dir));
        assert_eq!(guide2.current_stage, "03_survey");

        let surv = recomp_survey(
            &cfg,
            &RecompSurveyOptions { work_or_exefs_dir: work_dir.clone(), reference_exefs_dir: None, dry_run: false },
            &runner,
        )
        .unwrap();
        assert_eq!(surv.insn_counts.get("svc"), Some(&12));
        assert!(work_dir.join("survey-summary.json").is_file());

        // Diagnose synthetic run log.
        let log_file = root.join("run.log");
        std::fs::write(&log_file, b"[RED] abort").unwrap();
        let diag = recomp_diagnose(
            &cfg,
            &RecompDiagnoseOptions { log_path: log_file, logcat_path: None, exit_info_path: None, tail_lines: 20 },
            &runner,
        )
        .unwrap();
        assert!(!diag.ok);
        assert_eq!(diag.verdict_kind, "host_fatal");
        assert!(diag.recommended_actions.iter().any(|a| a.area == "dm/host"));

        std::fs::remove_dir_all(&root).unwrap();
    }

    fn synthetic_nso_with_build_and_code(build_id_16: &[u8; 16], code: &[u8]) -> Vec<u8> {
        let mut buf = vec![0u8; 0x100 + code.len()];
        buf[0..4].copy_from_slice(b"NSO0");
        buf[0x10..0x14].copy_from_slice(&0x100u32.to_le_bytes());
        buf[0x18..0x1C].copy_from_slice(&(code.len() as u32).to_le_bytes());
        let end = 0x100 + code.len();
        buf[0x20..0x24].copy_from_slice(&(end as u32).to_le_bytes());
        buf[0x24..0x28].copy_from_slice(&(code.len() as u32).to_le_bytes());
        buf[0x30..0x34].copy_from_slice(&(end as u32).to_le_bytes());
        buf[0x34..0x38].copy_from_slice(&(code.len() as u32).to_le_bytes());
        buf[0x40..0x50].copy_from_slice(build_id_16);
        buf[0x100..].copy_from_slice(code);
        buf
    }

    #[test]
    fn build_importer_plans_dry_run_checks_missing_tools_and_builds_with_fake_runner() {
        let root = temp_dir("importer");
        let cfg = make_fake_toolchain(&root);
        let repo = PathBuf::from(cfg.peanuts_repo.as_ref().unwrap());
        let fake_cmake = root.join(if cfg!(windows) { "cmake.exe" } else { "cmake" });
        let fake_gcc = root.join(if cfg!(windows) { "gcc.exe" } else { "gcc" });
        std::fs::write(&fake_cmake, b"").unwrap();
        std::fs::write(&fake_gcc, b"").unwrap();

        let noop_runner = FakeRunner {
            calls: RefCell::new(Vec::new()),
            responder: Box::new(|_, _| CmdOutput { status: 0, stdout: String::new(), stderr: String::new() }),
        };

        // Dry-run works even with missing cmake/gcc and plans configure + build into default build_dir.
        let dry = build_importer_with_tools(
            &cfg,
            &RecompBuildImporterOptions { build_dir: None, dry_run: true },
            &noop_runner,
            None,
            None,
            None,
        )
        .unwrap();
        assert!(dry.ok && dry.dry_run);
        assert_eq!(dry.build_dir, repo.join("peanuts").join(".build").join("nximport").display().to_string());
        assert_eq!(dry.planned_commands.len(), 2);
        assert!(noop_runner.calls.borrow().is_empty());
        if cfg!(windows) {
            assert_eq!(dry.generator.as_deref(), Some("MinGW Makefiles"));
            assert!(dry.planned_commands[0].contains("MinGW Makefiles"));
        }

        // Non-dry-run gives coded errors when cmake or gcc is missing.
        let no_cmake = build_importer_with_tools(
            &cfg,
            &RecompBuildImporterOptions { build_dir: None, dry_run: false },
            &noop_runner,
            None,
            Some(fake_gcc.clone()),
            None,
        )
        .unwrap_err();
        assert_eq!(no_cmake.code(), Some("recomp.toolchain_missing"));
        assert!(no_cmake.to_string().contains("cmake"));

        let no_gcc = build_importer_with_tools(
            &cfg,
            &RecompBuildImporterOptions { build_dir: None, dry_run: false },
            &noop_runner,
            Some(fake_cmake.clone()),
            None,
            None,
        )
        .unwrap_err();
        assert_eq!(no_gcc.code(), Some("recomp.toolchain_missing"));
        assert!(no_gcc.to_string().to_ascii_lowercase().contains("gcc"));

        // Live build with fake runner creates nximport_cli binary.
        let custom_build = root.join("custom-build");
        let build_runner = FakeRunner {
            calls: RefCell::new(Vec::new()),
            responder: Box::new(|_, args| {
                if args.iter().any(|a| a == "--build") {
                    let b_idx = args.iter().position(|a| a == "--build").unwrap() + 1;
                    let exe = if cfg!(windows) { "nximport_cli.exe" } else { "nximport_cli" };
                    std::fs::write(Path::new(&args[b_idx]).join(exe), b"MZ").unwrap();
                }
                CmdOutput { status: 0, stdout: "built\n".into(), stderr: String::new() }
            }),
        };
        let built = build_importer_with_tools(
            &cfg,
            &RecompBuildImporterOptions { build_dir: Some(custom_build.clone()), dry_run: false },
            &build_runner,
            Some(fake_cmake),
            Some(fake_gcc),
            None,
        )
        .unwrap();
        assert!(built.ok && !built.dry_run);
        assert_eq!(build_runner.calls.borrow().len(), 2);
        assert!(built.binary_path.is_some());

        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn survey_includes_profile_guess_and_shader_split_when_romfs_present() {
        let root = temp_dir("survey-romfs");
        let cfg = make_fake_toolchain(&root);
        let work = root.join("work");
        std::fs::create_dir_all(work.join("exefs")).unwrap();
        std::fs::create_dir_all(work.join("romfs")).unwrap();
        let nso = synthetic_nso_with_build_and_code(&[0x22; 16], &[0u8; 0x40]);
        std::fs::write(work.join("exefs").join("main"), &nso).unwrap();

        let runner = FakeRunner {
            calls: RefCell::new(Vec::new()),
            responder: Box::new(|_, args| {
                if args.iter().any(|a| a.contains("profile_guess.py")) {
                    return CmdOutput {
                        status: 0,
                        stdout: "SDK 16, system resource 0 MB\nmodules\tmain sdk\t# guessed\n".into(),
                        stderr: String::new(),
                    };
                }
                CmdOutput { status: 0, stdout: "svc: 3\n".into(), stderr: String::new() }
            }),
        };

        let rep = recomp_survey(
            &cfg,
            &RecompSurveyOptions { work_or_exefs_dir: work.clone(), reference_exefs_dir: None, dry_run: false },
            &runner,
        )
        .unwrap();
        assert!(rep.planned_commands.iter().any(|c| c.contains("profile_guess.py")));
        assert!(rep.planned_commands.iter().any(|c| c.contains("shader_split.py")));
        assert_eq!(rep.profile_guess_lines.len(), 2);
        assert!(rep.profile_guess_lines[1].starts_with("modules\t"));

        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn port_update_maps_offsets_checks_patches_and_generates_build_snippet() {
        let root = temp_dir("port-update");
        let cfg = make_fake_toolchain(&root);

        let old_dump = root.join("old_dump");
        let new_dump = root.join("new_dump");
        std::fs::create_dir_all(old_dump.join("exefs")).unwrap();
        std::fs::create_dir_all(new_dump.join("exefs")).unwrap();

        let mut old_code = vec![0u8; 0x80];
        old_code[0x10..0x14].copy_from_slice(&[0x1F, 0x20, 0x03, 0xD5]);
        old_code[0x20..0x24].copy_from_slice(&[0xAA, 0xBB, 0xCC, 0xDD]);
        let mut new_code = vec![0u8; 0x80];
        new_code[0x10..0x14].copy_from_slice(&[0x00, 0x00, 0x00, 0x00]); // shifted away from 0x10
        new_code[0x20..0x24].copy_from_slice(&[0x1F, 0x20, 0x03, 0xD5]); // moved to 0x20
        new_code[0x40..0x44].copy_from_slice(&[0xAA, 0xBB, 0xCC, 0xDD]); // pattern moved to 0x40

        let old_bid = [0x11u8; 16];
        let new_bid = [0xAB, 0xCD, 0xEF, 0x01, 0x23, 0x45, 0x67, 0x89, 0x10, 0x20, 0x30, 0x40, 0x50, 0x60, 0x70, 0x80];
        std::fs::write(old_dump.join("exefs").join("main"), synthetic_nso_with_build_and_code(&old_bid, &old_code))
            .unwrap();
        std::fs::write(new_dump.join("exefs").join("main"), synthetic_nso_with_build_and_code(&new_bid, &new_code))
            .unwrap();

        let proj = root.join("project");
        std::fs::create_dir_all(proj.join("profile")).unwrap();
        std::fs::write(
            proj.join("mistel.toml"),
            br#"format = "mistel-project/1"
id = "example/port-test"
title_id = "0100000000ABC000"
name = "Port Test"
version = "1.0.0"

[game]
platform = "switch"
program_id = "0100000000ABC000"
engine = "sead"

[builds."1.0.0"]
main = "11111111111111111111111111111111"
status = "verified"
shaders = "base"

[targets.peanuts]
core_api = 2
"#,
        )
        .unwrap();
        std::fs::write(
            proj.join("profile").join("patches.toml"),
            br#"format = "patch-ops/1"

[[op]]
id = "fps-offset"
op = "fps_interval"
site = 0x10
expect = "1F 20 03 D5"
mode = "from_target_fps"

[[op]]
id = "pattern-nop"
op = "nop"
site = { find = "AA BB CC DD", offset = 0, section = "code" }
count = 1
expect = "AA BB CC DD"

[[raw_cut]]
id = "raw-cut"
site = 0x14
expect = "00 00 00 00"
bytes = "1F 20 03 D5"
reason = "synthetic cut"
"#,
        )
        .unwrap();

        let runner = FakeRunner {
            calls: RefCell::new(Vec::new()),
            responder: Box::new(|_, args| {
                if args.iter().any(|a| a.contains("nso.py")) {
                    let out_path = Path::new(&args[2]);
                    std::fs::write(out_path, b"ORIGBIN").unwrap();
                    return CmdOutput { status: 0, stdout: "ok\n".into(), stderr: String::new() };
                }
                if args.iter().any(|a| a.contains("nso_fnmap.py")) {
                    return CmdOutput {
                        status: 0,
                        stdout: "functions old 10 new 10, unique exact matches 10\n\
                                 0x10 \u{2192} 0x20  code  exact  old fn 0x0+0x10 \u{2192} new 0x10\n\
                                 0x14 -> 0x24  code  near 0.910  old fn 0x0+0x14 -> new 0x10\n"
                            .into(),
                        stderr: String::new(),
                    };
                }
                CmdOutput { status: 0, stdout: String::new(), stderr: String::new() }
            }),
        };

        // Pass new_exefs_dir ending in /exefs to verify parent normalization for dump checks.
        let rep = recomp_port_update(
            &cfg,
            &RecompPortUpdateOptions {
                old_exefs_dir: old_dump.join("exefs"),
                new_exefs_dir: new_dump.join("exefs"),
                project_dir: proj.clone(),
                version_label: Some("1.0.4".into()),
                dry_run: false,
            },
            &runner,
        )
        .unwrap();

        assert!(rep.ok && !rep.dry_run);
        assert_eq!(rep.old_build_id_16.as_deref(), Some("11111111111111111111111111111111"));
        assert_eq!(rep.new_build_id_16.as_deref(), Some("ABCDEF01234567891020304050607080"));
        assert!(rep.build_toml_snippet.contains("[builds.\"1.0.4\"]"));
        assert!(rep.build_toml_snippet.contains("main = \"ABCDEF01234567891020304050607080\""));
        assert!(rep.build_toml_snippet.contains("status = \"untested\""));
        assert!(rep.build_toml_snippet.contains("shaders = \"base\""));

        assert_eq!(rep.ported_items.len(), 2);
        assert_eq!(rep.ported_items[0].id, "fps-offset");
        assert_eq!(rep.ported_items[0].old_offset, 0x10);
        assert_eq!(rep.ported_items[0].new_offset, Some(0x20));
        assert_eq!(rep.ported_items[0].method, "exact");
        assert_eq!(rep.ported_items[1].id, "raw-cut");
        assert_eq!(rep.ported_items[1].kind, "raw_cut");
        assert_eq!(rep.ported_items[1].new_offset, Some(0x24));
        assert_eq!(rep.ported_items[1].method, "near");

        // Pattern op matched at 0x40 in new build; old offset ops still mismatched until edited.
        assert!(rep.patches_after.dump_checked);
        let pat_item = rep.patches_after.items.iter().find(|i| i.id.as_deref() == Some("pattern-nop")).unwrap();
        assert_eq!(pat_item.status, "ok");
        assert_eq!(pat_item.resolved_offset, Some(0x40));

        // Temp .recomp-port-tmp directory must be cleaned up.
        assert!(!root.join(".recomp-port-tmp").exists());

        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn engine_registry_syncs_and_connects_local_and_git_repos() {
        let root = temp_dir("engines");
        let cfg_dir = root.join("cfg");
        let engines_dir = root.join("engines");
        let local_repo = root.join("local-peanuts");
        std::fs::create_dir_all(&local_repo).unwrap();

        // Empty config lists built-in engines cleanly.
        let empty = load_recomp_env(&cfg_dir).unwrap();
        assert_eq!(empty.active_engine.as_deref(), Some("peanuts"));
        let catalog = list_engines(&empty, &engines_dir);
        assert!(catalog.iter().any(|e| e.id == "peanuts" && e.official_repo.is_some() && !e.connected));
        assert!(catalog.iter().any(|e| e.id == "pc-native" && e.status == "planned"));

        // Linking a local folder populates both engines["peanuts"] and peanuts_repo.
        let noop = FakeRunner {
            calls: RefCell::new(Vec::new()),
            responder: Box::new(|_, _| CmdOutput { status: 0, stdout: String::new(), stderr: String::new() }),
        };
        let linked = recomp_connect_engine(
            &cfg_dir,
            &engines_dir,
            &ConnectEngineOptions {
                engine_id: "peanuts".into(),
                local_path: Some(local_repo.clone()),
                set_active: true,
                ..Default::default()
            },
            &noop,
        )
        .unwrap();
        assert_eq!(linked.action, "linked_local");
        assert!(linked.active);

        let reloaded = load_recomp_env(&cfg_dir).unwrap();
        assert_eq!(reloaded.peanuts_repo.as_deref(), Some(local_repo.to_string_lossy().as_ref()));
        assert_eq!(reloaded.engines.get("peanuts").map(String::as_str), Some(local_repo.to_string_lossy().as_ref()));

        let after_link = list_engines(&reloaded, &engines_dir);
        assert!(after_link.iter().any(|e| e.id == "peanuts" && e.connected && e.active));

        // Official clone dry run builds git clone command against igawa6 dev without executing.
        let clone_dest = engines_dir.join("peanuts-cloned");
        let dry = recomp_connect_engine(
            &cfg_dir,
            &engines_dir,
            &ConnectEngineOptions {
                engine_id: "peanuts".into(),
                target_dir: Some(clone_dest.clone()),
                set_active: true,
                dry_run: true,
                ..Default::default()
            },
            &noop,
        )
        .unwrap();
        assert!(dry.dry_run && dry.action == "cloned_repo");
        assert!(dry.planned_commands[0].contains(PEANUTS_OFFICIAL_REPO));
        assert!(noop.calls.borrow().is_empty());

        // Mocked live clone creates repo dir and switches to updated_repo on second call.
        let clone_runner = FakeRunner {
            calls: RefCell::new(Vec::new()),
            responder: Box::new(|_, args| {
                if args.first().map(String::as_str) == Some("clone") {
                    let dst = Path::new(args.last().unwrap());
                    std::fs::create_dir_all(dst.join(".git")).unwrap();
                }
                CmdOutput { status: 0, stdout: "ok\n".into(), stderr: String::new() }
            }),
        };
        let cloned = recomp_connect_engine(
            &cfg_dir,
            &engines_dir,
            &ConnectEngineOptions {
                engine_id: "peanuts".into(),
                target_dir: Some(clone_dest.clone()),
                set_active: true,
                dry_run: false,
                ..Default::default()
            },
            &clone_runner,
        )
        .unwrap();
        assert_eq!(cloned.action, "cloned_repo");

        let pulled = recomp_connect_engine(
            &cfg_dir,
            &engines_dir,
            &ConnectEngineOptions {
                engine_id: "peanuts".into(),
                target_dir: Some(clone_dest),
                set_active: true,
                dry_run: false,
                ..Default::default()
            },
            &clone_runner,
        )
        .unwrap();
        assert_eq!(pulled.action, "updated_repo");
        assert_eq!(clone_runner.calls.borrow().len(), 2);

        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn coded_recomp_errors_and_managed_toolchain_discovery_work() {
        let root = temp_dir("coded");
        let tc = root.join("toolchain");
        let bin = tc.join("bin");
        let env_lib_bin = tc.join("env").join("Library").join("bin");
        let env_root = tc.join("env");
        std::fs::create_dir_all(&bin).unwrap();
        std::fs::create_dir_all(&env_lib_bin).unwrap();
        std::fs::create_dir_all(&env_root).unwrap();

        let py_exe = env_root.join(if cfg!(windows) { "python.exe" } else { "bin/python3" });
        if let Some(p) = py_exe.parent() {
            std::fs::create_dir_all(p).unwrap();
        }
        std::fs::write(&py_exe, b"py").unwrap();

        let nx_exe = bin.join(if cfg!(windows) { "nximport_cli.exe" } else { "nximport_cli" });
        std::fs::write(&nx_exe, b"nx").unwrap();

        let cmake_exe = env_lib_bin.join(if cfg!(windows) { "cmake.exe" } else { "cmake" });
        if !cfg!(windows) {
            std::fs::write(tc.join("env").join("bin").join("cmake"), b"cm").unwrap();
        } else {
            std::fs::write(&cmake_exe, b"cm").unwrap();
        }

        let empty = RecompEnvConfig::default();
        let runner = FakeRunner {
            calls: RefCell::new(Vec::new()),
            responder: Box::new(|_, _| CmdOutput { status: 0, stdout: String::new(), stderr: String::new() }),
        };

        let sample_input = root.join("Game.nsp");
        std::fs::write(&sample_input, b"PFS0").unwrap();
        let err_imp = recomp_probe(&empty, std::slice::from_ref(&sample_input), &runner).unwrap_err();
        assert_eq!(err_imp.code(), Some("recomp.importer_missing"));

        let work_empty = root.join("w");
        std::fs::create_dir_all(work_empty.join("exefs")).unwrap();
        std::fs::write(work_empty.join("exefs").join("main"), b"NSO0").unwrap();
        let err_eng = recomp_survey(
            &empty,
            &RecompSurveyOptions { work_or_exefs_dir: work_empty, reference_exefs_dir: None, dry_run: true },
            &runner,
        )
        .unwrap_err();
        assert_eq!(err_eng.code(), Some("recomp.engine_missing"));

        let cfg = RecompEnvConfig { toolchain_dir: Some(tc.display().to_string()), ..Default::default() };
        assert_eq!(resolve_python(&cfg), Some(py_exe));
        assert_eq!(resolve_nximport_cli(&cfg, None), Some(nx_exe));
        if cfg!(windows) {
            assert_eq!(find_cmake_bin(&cfg), Some(cmake_exe));
        }

        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn layout_helpers_and_commands_support_restructured_and_legacy_repos() {
        for (tag, layout) in
            [("restructured", PeanutsRepoLayout::Restructured), ("legacy", PeanutsRepoLayout::LegacyDm)]
        {
            let root = temp_dir(&format!("layout-{tag}"));
            let cfg = make_fake_toolchain_for_layout(&root, layout);
            let repo = PathBuf::from(cfg.peanuts_repo.as_ref().unwrap());

            assert_eq!(detect_repo_layout(&repo), layout);
            match layout {
                PeanutsRepoLayout::Restructured => {
                    assert_eq!(resolve_importer_src_dir(&repo), Some(repo.join("engine/peanuts/import")));
                    assert_eq!(resolve_packer_dir(&repo), Some(repo.join("packer")));
                    assert_eq!(resolve_games_dir(&repo), Some(repo.join("games")));
                    assert_eq!(resolve_host_dir(&repo), Some(repo.join("engine/host")));
                    assert_eq!(
                        resolve_repo_tool(&repo, "peanuts_build.py"),
                        Some(repo.join("scripts/peanuts_build.py"))
                    );
                    assert_eq!(resolve_repo_tool(&repo, "shader_split.py"), Some(repo.join("packer/shader_split.py")));
                    assert_eq!(resolve_repo_tool(&repo, "profile_guess.py"), Some(repo.join("games/profile_guess.py")));
                }
                PeanutsRepoLayout::LegacyDm => {
                    assert_eq!(resolve_importer_src_dir(&repo), Some(repo.join("dm/peanuts/import")));
                    assert_eq!(resolve_packer_dir(&repo), Some(repo.join("dm/tools")));
                    assert_eq!(resolve_games_dir(&repo), Some(repo.join("dm/games")));
                    assert_eq!(resolve_host_dir(&repo), Some(repo.join("dm/host")));
                    assert_eq!(
                        resolve_repo_tool(&repo, "peanuts_build.py"),
                        Some(repo.join("peanuts/scripts/peanuts_build.py"))
                    );
                    assert_eq!(
                        resolve_repo_tool(&repo, "shader_split.py"),
                        Some(repo.join("dm/gfx/tools/shader_split.py"))
                    );
                    assert_eq!(
                        resolve_repo_tool(&repo, "profile_guess.py"),
                        Some(repo.join("dm/games/profile_guess.py"))
                    );
                }
            }

            // recomp_doctor
            let doc = recomp_doctor(&cfg);
            assert!(
                doc.ready_for_ingest && doc.ready_for_survey && doc.ready_for_pack && doc.ready_for_diagnose,
                "doctor failed for {tag}: {doc:?}"
            );

            // recomp_build_importer (dry_run)
            let noop_runner = FakeRunner {
                calls: RefCell::new(Vec::new()),
                responder: Box::new(|_, _| CmdOutput { status: 0, stdout: String::new(), stderr: String::new() }),
            };
            let imp = recomp_build_importer(
                &cfg,
                &RecompBuildImporterOptions { build_dir: None, dry_run: true },
                &noop_runner,
            )
            .unwrap();
            assert!(imp.ok && imp.dry_run);
            let expected_src = resolve_importer_src_dir(&repo).unwrap().display().to_string();
            assert!(imp.planned_commands[0].contains(&expected_src));
            let expected_bld = match layout {
                PeanutsRepoLayout::Restructured => repo.join(".build").join("nximport"),
                PeanutsRepoLayout::LegacyDm => repo.join("peanuts").join(".build").join("nximport"),
            };
            assert_eq!(imp.build_dir, expected_bld.display().to_string());

            // recomp_survey
            let work = root.join("survey-work");
            std::fs::create_dir_all(work.join("exefs")).unwrap();
            std::fs::create_dir_all(work.join("romfs")).unwrap();
            std::fs::write(
                work.join("exefs").join("main"),
                synthetic_nso_with_build_and_code(&[0x33; 16], &[0u8; 0x40]),
            )
            .unwrap();
            let survey_runner = FakeRunner {
                calls: RefCell::new(Vec::new()),
                responder: Box::new(|_, args| {
                    if args.iter().any(|a| a.contains("insn_census.py")) {
                        return CmdOutput { status: 0, stdout: "svc: 2\n".into(), stderr: String::new() };
                    }
                    if args.iter().any(|a| a.contains("profile_guess.py")) {
                        return CmdOutput { status: 0, stdout: "modules\tmain\n".into(), stderr: String::new() };
                    }
                    CmdOutput { status: 0, stdout: "ok\n".into(), stderr: String::new() }
                }),
            };
            let surv = recomp_survey(
                &cfg,
                &RecompSurveyOptions { work_or_exefs_dir: work.clone(), reference_exefs_dir: None, dry_run: false },
                &survey_runner,
            )
            .unwrap();
            assert!(surv.ok);
            assert_eq!(surv.insn_counts.get("svc"), Some(&2));
            let expected_host = resolve_host_dir(&repo).unwrap().display().to_string();
            assert!(surv.planned_commands.iter().any(|c| c.contains(&expected_host)));
            assert!(surv.planned_commands.iter().any(|c| c.contains("shader_split.py")));

            // recomp_pack (dry_run)
            let nup_in = root.join("game.nup");
            std::fs::write(&nup_in, b"NUP1").unwrap();
            let pack = recomp_pack(
                &cfg,
                &RecompPackOptions { inputs: vec![nup_in], dry_run: true, ..Default::default() },
                &noop_runner,
            )
            .unwrap();
            assert!(pack.ok && pack.dry_run);
            let expected_build_py = resolve_repo_tool(&repo, "peanuts_build.py").unwrap().display().to_string();
            assert!(pack.planned_commands[0].contains(&expected_build_py));

            // recomp_diagnose
            let log_file = root.join("run.log");
            std::fs::write(&log_file, b"[RED] abort").unwrap();
            let diag_runner = FakeRunner {
                calls: RefCell::new(Vec::new()),
                responder: Box::new(|_, _| {
                    CmdOutput {
                    status: 0,
                    stdout: r#"{"stage":{"number":5,"name":"host"},"verdict":{"kind":"host_fatal","label":"host FATAL","cause":"unhooked SVC"},"crash":{"text":"nn::sm::Initialize abort"}}"#.into(),
                    stderr: String::new(),
                }
                }),
            };
            let diag = recomp_diagnose(
                &cfg,
                &RecompDiagnoseOptions { log_path: log_file, logcat_path: None, exit_info_path: None, tail_lines: 20 },
                &diag_runner,
            )
            .unwrap();
            let expected_area = match layout {
                PeanutsRepoLayout::Restructured => "engine/host",
                PeanutsRepoLayout::LegacyDm => "dm/host",
            };
            assert!(diag.recommended_actions.iter().any(|a| a.area == expected_area));

            // recomp_port_update
            let old_dump = root.join("old_dump");
            let new_dump = root.join("new_dump");
            std::fs::create_dir_all(old_dump.join("exefs")).unwrap();
            std::fs::create_dir_all(new_dump.join("exefs")).unwrap();
            std::fs::write(
                old_dump.join("exefs").join("main"),
                synthetic_nso_with_build_and_code(&[0x11; 16], &[0u8; 0x40]),
            )
            .unwrap();
            std::fs::write(
                new_dump.join("exefs").join("main"),
                synthetic_nso_with_build_and_code(&[0x22; 16], &[0u8; 0x40]),
            )
            .unwrap();
            let proj = root.join("project");
            std::fs::create_dir_all(proj.join("profile")).unwrap();
            std::fs::write(
                proj.join("mistel.toml"),
                b"format = \"mistel-project/1\"\nid = \"example/layout\"\ntitle_id = \"0100000000ABC000\"\nname = \"Layout\"\nversion = \"1.0.0\"\n\n[game]\nplatform = \"switch\"\nprogram_id = \"0100000000ABC000\"\nengine = \"sead\"\n\n[targets.peanuts]\ncore_api = 2\n",
            )
            .unwrap();
            std::fs::write(
                proj.join("profile").join("patches.toml"),
                b"format = \"patch-ops/1\"\n\n[[op]]\nid = \"fps\"\nop = \"nop\"\nsite = 0x10\ncount = 1\nexpect = \"00 00 00 00\"\n",
            )
            .unwrap();
            let port = recomp_port_update(
                &cfg,
                &RecompPortUpdateOptions {
                    old_exefs_dir: old_dump,
                    new_exefs_dir: new_dump,
                    project_dir: proj,
                    version_label: Some("1.1.0".into()),
                    dry_run: true,
                },
                &noop_runner,
            )
            .unwrap();
            assert!(port.ok && port.dry_run);
            assert_eq!(port.planned_commands.len(), 3, "warnings: {:?}", port.warnings);
            let expected_nso = resolve_repo_tool(&repo, "nso.py").unwrap().display().to_string();
            let expected_fnmap = resolve_repo_tool(&repo, "nso_fnmap.py").unwrap().display().to_string();
            assert!(port.planned_commands[0].contains(&expected_nso));
            assert!(port.planned_commands[2].contains(&expected_fnmap));

            std::fs::remove_dir_all(&root).unwrap();
        }
    }

    #[test]
    fn restructured_layout_precedes_leftover_dm_and_discovers_built_importer() {
        let root = temp_dir("layout-precedence");
        let cfg = make_fake_toolchain_for_layout(&root, PeanutsRepoLayout::Restructured);
        let repo = PathBuf::from(cfg.peanuts_repo.as_ref().unwrap());

        // Add leftover legacy dm/ files alongside restructured layout.
        std::fs::create_dir_all(repo.join("dm/peanuts/import")).unwrap();
        std::fs::write(repo.join("dm/peanuts/import/CMakeLists.txt"), b"").unwrap();
        std::fs::create_dir_all(repo.join("dm/tools")).unwrap();
        std::fs::write(repo.join("dm/tools/nso.py"), b"").unwrap();

        assert_eq!(detect_repo_layout(&repo), PeanutsRepoLayout::Restructured);
        assert_eq!(resolve_importer_src_dir(&repo), Some(repo.join("engine/peanuts/import")));
        assert_eq!(resolve_packer_dir(&repo), Some(repo.join("packer")));
        assert_eq!(resolve_repo_tool(&repo, "nso.py"), Some(repo.join("packer/nso.py")));

        // resolve_nximport_cli finds .build/nximport/<exe> in restructured repo without explicit cfg override.
        let exe_name = if cfg!(windows) { "nximport_cli.exe" } else { "nximport_cli" };
        let built = repo.join(".build").join("nximport").join(exe_name);
        std::fs::create_dir_all(built.parent().unwrap()).unwrap();
        std::fs::write(&built, b"MZ").unwrap();
        let no_override = RecompEnvConfig { nximport_cli: None, ..cfg };
        assert_eq!(resolve_nximport_cli(&no_override, Some(&repo)), Some(built));

        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn legacy_checkout_ignores_empty_leftover_restructured_dirs() {
        let root = temp_dir("legacy-empty-leftovers");
        let cfg = make_fake_toolchain_for_layout(&root, PeanutsRepoLayout::LegacyDm);
        let repo = PathBuf::from(cfg.peanuts_repo.as_ref().unwrap());

        // Empty leftover restructured directories (and an empty __pycache__) must not hijack LegacyDm detection.
        std::fs::create_dir_all(repo.join("packer").join("__pycache__")).unwrap();
        std::fs::create_dir_all(repo.join("games").join("__pycache__")).unwrap();
        std::fs::create_dir_all(repo.join("engine/host")).unwrap();
        std::fs::create_dir_all(repo.join("engine/peanuts/import")).unwrap();

        assert_eq!(detect_repo_layout(&repo), PeanutsRepoLayout::LegacyDm);
        assert_eq!(resolve_importer_src_dir(&repo), Some(repo.join("dm/peanuts/import")));
        assert_eq!(resolve_packer_dir(&repo), Some(repo.join("dm/tools")));
        assert_eq!(resolve_games_dir(&repo), Some(repo.join("dm/games")));
        assert_eq!(resolve_host_dir(&repo), Some(repo.join("dm/host")));
        assert_eq!(resolve_repo_tool(&repo, "nso.py"), Some(repo.join("dm/tools/nso.py")));

        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn stale_active_engine_heals_to_peanuts() {
        let root = temp_dir("stale-active-engine");
        let peanuts_dir = root.join("peanuts-repo");
        std::fs::create_dir_all(&peanuts_dir).unwrap();

        let mut engines = BTreeMap::new();
        engines.insert("peanuts".to_string(), peanuts_dir.display().to_string());
        let cfg = RecompEnvConfig {
            active_engine: Some("unknown".to_string()),
            peanuts_repo: Some(peanuts_dir.display().to_string()),
            engines,
            ..Default::default()
        };

        let norm = normalize_env(&cfg);
        assert_eq!(norm.active_engine.as_deref(), Some("peanuts"));
        assert_eq!(resolve_repo(&cfg), Some(peanuts_dir));

        std::fs::remove_dir_all(&root).unwrap();
    }
}
