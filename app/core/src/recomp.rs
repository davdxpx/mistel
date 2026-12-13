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

use mncf::write::{key as toml_key, string as toml_string};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::dump::{inspect_dump, DumpReport};
use crate::error::{io_error, read, write_atomic, Error, Result};
use crate::project::load_project;

const ENV_FILE: &str = "recomp-env.toml";

/// Local-only toolchain configuration stored in Mistel's app config folder (`recomp-env.toml`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecompEnvConfig {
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
    pub checklist: Vec<SurveyChecklistItem>,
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

/// Result of running or planning `peanuts/scripts/peanuts_build.py`.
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

/// Normalized summary of a run log parsed via `dm/tools/log_digest.py --json`.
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

fn format_recomp_env_toml(cfg: &RecompEnvConfig) -> String {
    let mut out =
        String::from("# Local Mistel recompilation toolchain paths (this PC only)\nformat = \"mistel-recomp-env/1\"\n");
    for (k, v) in [
        ("peanuts_repo", &cfg.peanuts_repo),
        ("prod_keys", &cfg.prod_keys),
        ("firmware", &cfg.firmware),
        ("python", &cfg.python),
        ("nximport_cli", &cfg.nximport_cli),
        ("work_root", &cfg.work_root),
    ] {
        if let Some(val) = opt_clean(v) {
            out.push_str(&format!("{} = {}\n", toml_key(k), toml_string(&val)));
        }
    }
    out
}

/// Loads `recomp-env.toml` from Mistel's app config directory (empty defaults if not saved yet).
pub fn load_recomp_env(config_dir: &Path) -> Result<RecompEnvConfig> {
    let path = config_dir.join(ENV_FILE);
    if !path.is_file() {
        return Ok(RecompEnvConfig::default());
    }
    let bytes = read(&path)?;
    let text = String::from_utf8(bytes).map_err(|_| Error::Value(format!("{} is not valid UTF-8", path.display())))?;
    let parsed = mncf::parse_toml(&text)?;
    let pick = |k: &str| parsed.get(k).and_then(|v| v.as_str()).map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
    Ok(RecompEnvConfig {
        peanuts_repo: pick("peanuts_repo"),
        prod_keys: pick("prod_keys"),
        firmware: pick("firmware"),
        python: pick("python"),
        nximport_cli: pick("nximport_cli"),
        work_root: pick("work_root"),
    })
}

/// Validates and atomically writes `recomp-env.toml` (with LF line endings).
pub fn save_recomp_env(config_dir: &Path, cfg: &RecompEnvConfig) -> Result<RecompEnvConfig> {
    let normalized = RecompEnvConfig {
        peanuts_repo: opt_clean(&cfg.peanuts_repo),
        prod_keys: opt_clean(&cfg.prod_keys),
        firmware: opt_clean(&cfg.firmware),
        python: opt_clean(&cfg.python),
        nximport_cli: opt_clean(&cfg.nximport_cli),
        work_root: opt_clean(&cfg.work_root),
    };
    std::fs::create_dir_all(config_dir).map_err(|e| io_error(config_dir, &e))?;
    let content = format_recomp_env_toml(&normalized);
    write_atomic(&config_dir.join(ENV_FILE), content.as_bytes())?;
    Ok(normalized)
}

/// Merges a saved config with optional per-call overrides.
pub fn merge_env(base: &RecompEnvConfig, over: Option<&RecompEnvConfig>) -> RecompEnvConfig {
    let Some(o) = over else {
        return base.clone();
    };
    RecompEnvConfig {
        peanuts_repo: opt_clean(&o.peanuts_repo).or_else(|| opt_clean(&base.peanuts_repo)),
        prod_keys: opt_clean(&o.prod_keys).or_else(|| opt_clean(&base.prod_keys)),
        firmware: opt_clean(&o.firmware).or_else(|| opt_clean(&base.firmware)),
        python: opt_clean(&o.python).or_else(|| opt_clean(&base.python)),
        nximport_cli: opt_clean(&o.nximport_cli).or_else(|| opt_clean(&base.nximport_cli)),
        work_root: opt_clean(&o.work_root).or_else(|| opt_clean(&base.work_root)),
    }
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

fn resolve_repo(cfg: &RecompEnvConfig) -> Option<PathBuf> {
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
    None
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

fn resolve_python(cfg: &RecompEnvConfig) -> Option<PathBuf> {
    if let Some(p) = opt_clean(&cfg.python) {
        let pb = PathBuf::from(p);
        if pb.is_file() {
            return Some(pb);
        }
    }
    find_in_path(if cfg!(windows) { &["python.exe", "python3.exe"] } else { &["python3", "python"] })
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
    if let Some(r) = repo {
        let exe = if cfg!(windows) { "nximport_cli.exe" } else { "nximport_cli" };
        for rel in [
            r.join("peanuts").join(".build").join("nximport").join("Release").join(exe),
            r.join("peanuts").join(".build").join("nximport").join(exe),
        ] {
            if rel.is_file() {
                return Some(rel);
            }
        }
    }
    find_in_path(if cfg!(windows) { &["nximport_cli.exe"] } else { &["nximport_cli"] })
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

    let check_tool = |rel: &str| repo.as_ref().map(|r| r.join(rel)).filter(|p| p.is_file());
    let peanuts_build = check_tool("peanuts/scripts/peanuts_build.py");
    let pack_android = check_tool("scripts/pack_android.py");
    let log_digest = check_tool("dm/tools/log_digest.py");
    let insn_census = check_tool("dm/tools/insn_census.py");
    let nso_syms = check_tool("dm/tools/nso_syms.py");
    let loader_census = check_tool("dm/tools/loader_census.py");
    let survey_ok = insn_census.is_some() && nso_syms.is_some() && loader_census.is_some();

    let items = vec![
        DoctorCheckItem {
            id: "peanuts_repo".into(),
            ok: repo.is_some(),
            required: true,
            resolved_path: repo.as_ref().map(|p| p.display().to_string()),
            detail: if repo.is_some() {
                "peanuts-native repository checkout found.".into()
            } else {
                "Set peanuts_repo to your local peanuts-native checkout.".into()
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
                "Set prod_keys (or NX_KEYS / ~/.switch/prod.keys) to decrypt .nsp/.xci files.".into()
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
                "nximport_cli not built yet; build dm/peanuts/import or run peanuts_build.py once.".into()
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
                "Missing peanuts/scripts/peanuts_build.py or scripts/pack_android.py inside peanuts_repo.".into()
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
                "Missing one or more census scripts under dm/tools/.".into()
            },
        },
        DoctorCheckItem {
            id: "log_digest".into(),
            ok: log_digest.is_some(),
            required: true,
            resolved_path: log_digest.as_ref().map(|p| p.display().to_string()),
            detail: if log_digest.is_some() {
                "dm/tools/log_digest.py ready for structured run log diagnosis.".into()
            } else {
                "Missing dm/tools/log_digest.py inside peanuts_repo.".into()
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
        Error::Value("nximport_cli not found; build dm/peanuts/import or configure nximport_cli in Recomp Env.".into())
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
        return Err(Error::Value("Local prod.keys not found; configure prod_keys to probe .nsp/.xci files.".into()));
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
        return Err(Error::Value("Local prod.keys not found; configure prod_keys to ingest .nsp/.xci files.".into()));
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
    let repo =
        resolve_repo(cfg).ok_or_else(|| Error::Value("Set peanuts_repo to run Peanuts Native survey tools.".into()))?;
    let python = resolve_python(cfg)
        .ok_or_else(|| Error::Value("Python interpreter not found; configure python in Recomp Env.".into()))?;
    let (work_dir, exefs_dir) = resolve_exefs_dir(&opts.work_or_exefs_dir)?;
    let main_nso = exefs_dir.join("main");
    if !opts.dry_run && !main_nso.is_file() {
        return Err(Error::Value(format!("Missing main NSO at {}", main_nso.display())));
    }

    let insn_py = repo.join("dm/tools/insn_census.py");
    let syms_py = repo.join("dm/tools/nso_syms.py");
    let loader_py = repo.join("dm/tools/loader_census.py");
    for tool in [&insn_py, &syms_py, &loader_py] {
        if !tool.is_file() {
            return Err(Error::Value(format!("Missing survey tool: {}", tool.display())));
        }
    }

    let args_insn = vec![insn_py.display().to_string(), main_nso.display().to_string()];
    let ref_arg = opts.reference_exefs_dir.as_ref().map(|p| p.display().to_string()).unwrap_or_else(|| "-".into());
    let args_syms = vec![
        syms_py.display().to_string(),
        repo.join("dm/host").display().to_string(),
        ref_arg,
        exefs_dir.display().to_string(),
    ];
    let args_loader = vec![loader_py.display().to_string(), main_nso.display().to_string()];

    let planned_commands =
        vec![format_cmd(&python, &args_insn), format_cmd(&python, &args_syms), format_cmd(&python, &args_loader)];

    let mut insn_counts = BTreeMap::new();
    let mut syms_summary = Vec::new();
    let mut loader_summary = Vec::new();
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
            next_hint: "Any unhooked IPC symbol reaching nn::sm::Initialize needs a hook in dm/host/.".into(),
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

/// Runs or plans `peanuts/scripts/peanuts_build.py` (.nsp/.xci/update/.nup -> Android pack).
pub fn recomp_pack(
    cfg: &RecompEnvConfig,
    opts: &RecompPackOptions,
    runner: &dyn RecompRunner,
) -> Result<RecompPackReport> {
    if opts.inputs.is_empty() {
        return Err(Error::Value("Provide game .nsp/.xci files, a .nup file, or a dump directory.".into()));
    }
    let repo = resolve_repo(cfg).ok_or_else(|| Error::Value("Set peanuts_repo to run peanuts_build.py.".into()))?;
    let python = resolve_python(cfg)
        .ok_or_else(|| Error::Value("Python interpreter not found; configure python in Recomp Env.".into()))?;
    let build_py = repo.join("peanuts/scripts/peanuts_build.py");
    if !build_py.is_file() {
        return Err(Error::Value(format!("Missing build script at {}", build_py.display())));
    }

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

/// Runs `dm/tools/log_digest.py --json` and maps verdict, crashes, and symptoms to concrete agent actions.
pub fn recomp_diagnose(
    cfg: &RecompEnvConfig,
    opts: &RecompDiagnoseOptions,
    runner: &dyn RecompRunner,
) -> Result<RecompDiagnoseReport> {
    if !opts.log_path.exists() {
        return Err(Error::Value(format!("Log path does not exist: {}", opts.log_path.display())));
    }
    let repo =
        resolve_repo(cfg).ok_or_else(|| Error::Value("Set peanuts_repo to run dm/tools/log_digest.py.".into()))?;
    let python = resolve_python(cfg)
        .ok_or_else(|| Error::Value("Python interpreter not found; configure python in Recomp Env.".into()))?;
    let digest_py = repo.join("dm/tools/log_digest.py");
    if !digest_py.is_file() {
        return Err(Error::Value(format!("Missing log_digest tool at {}", digest_py.display())));
    }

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
    Ok(summarize_log_digest(digest))
}

fn summarize_log_digest(digest: Value) -> RecompDiagnoseReport {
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
            area: "dm/host".into(),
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
            "Configure local keys, repo, and toolchain",
            env_ready,
            if env_ready {
                "peanuts_repo, prod_keys, nximport_cli, and Python tools ready.".into()
            } else {
                "Set peanuts_repo, prod_keys, and build nximport_cli (run `mistel-cli recomp doctor`).".into()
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

    fn make_fake_toolchain(root: &Path) -> RecompEnvConfig {
        let repo = root.join("peanuts-native");
        for rel in [
            "dm/tools/insn_census.py",
            "dm/tools/nso_syms.py",
            "dm/tools/loader_census.py",
            "dm/tools/log_digest.py",
            "dm/host/hle_svc.c",
            "peanuts/scripts/peanuts_build.py",
            "scripts/pack_android.py",
        ] {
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
            peanuts_repo: Some(repo.display().to_string()),
            prod_keys: Some(keys.display().to_string()),
            firmware: Some(fw.display().to_string()),
            python: Some(py.display().to_string()),
            nximport_cli: Some(nx.display().to_string()),
            work_root: Some(root.join("work").display().to_string()),
        }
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
}
