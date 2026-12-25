//! Unified JSON tool registry and dispatcher shared by `mistel` and the local MCP server.
//!
//! Security guardrails enforced unconditionally:
//! - Safe local inspection, verification, diffing, display planning, content preview, unsigned project/kit export,
//!   and allowlisted test-sandbox lab bridge tools only
//!   (`dump.inspect`, `lab.targets`, `lab.push_artifact`, `lab.pull_seeds`, `lab.run_smoke`, `check.file`,
//!   `kit.verify`, `kit.export`, `kit.diff`, `targets.list`, `project.init`, `project.export`,
//!   `artifact.verify`, `display.plan`, `content.list`, `content.preview`, `profile.check_patches`,
//!   `recomp.engines`, `recomp.connect_engine`, `recomp.doctor`, `recomp.build_importer`, `recomp.probe`,
//!   `recomp.ingest`, `recomp.survey`, `recomp.pack`, `recomp.port_update`, `recomp.diagnose`, `recomp.next`).
//! - No signing tools, no private-key or OS keychain access, no dump mutation, and no release-package push.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::check;
use crate::content_patch::{self, MergeOptions};
use crate::display_plan::{self, OperationMode, SafeInsets};
use crate::dump;
use crate::error::read as core_read;
use crate::kit_export::{self, ExportOptions};
use crate::kit_verify;
use crate::kit_workflows;
use crate::lab::{LabRegistry, SmokeOptions};
use crate::profile_edit;
use crate::project::{self, DeviceReportDraft, ProjectInitOptions};
use crate::recomp::{
    self, ConnectEngineOptions, RecompBuildImporterOptions, RecompDiagnoseOptions, RecompEnvConfig,
    RecompIngestOptions, RecompPackOptions, RecompPortUpdateOptions, RecompSurveyOptions, SystemRecompRunner,
};
use crate::targets::TargetRegistry;

/// Tool descriptor compatible with both CLI schema inspection and MCP `tools/list`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolDefinition {
    pub name: String,
    pub description: String,
    pub input_schema: Value,
}

/// Result of running `check.file`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CheckFileReport {
    pub ok: bool,
    pub path: String,
    pub lines: Vec<String>,
}

/// Errors produced when dispatching a tool call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ToolError {
    Forbidden(String),
    UnknownTool(String),
    InvalidArguments(String),
    Execution(String),
}

impl std::fmt::Display for ToolError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ToolError::Forbidden(m)
            | ToolError::UnknownTool(m)
            | ToolError::InvalidArguments(m)
            | ToolError::Execution(m) => f.write_str(m),
        }
    }
}

impl std::error::Error for ToolError {}

/// Execution context for tool calls, injectable for deterministic testing.
pub struct AgentContext {
    pub lab: LabRegistry,
    pub targets: TargetRegistry,
}

impl Default for AgentContext {
    fn default() -> Self {
        Self { lab: LabRegistry::with_defaults(), targets: TargetRegistry::with_defaults() }
    }
}

impl AgentContext {
    pub fn with_lab(lab: LabRegistry) -> Self {
        Self { lab, targets: TargetRegistry::with_defaults() }
    }
}

/// Guardrail predicate: refuses any tool name associated with signing, private keys, or keystore access.
pub fn is_forbidden_tool_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    const FORBIDDEN_SUBSTRINGS: [&str; 6] = ["sign", "keygen", "keystore", "private_key", "secret", "release_push"];
    FORBIDDEN_SUBSTRINGS.iter().any(|bad| lower.contains(bad))
}

/// Returns the registered safe tool definitions for CLI and MCP `tools/list`.
pub fn list_tools() -> Vec<ToolDefinition> {
    let tools = vec![
        ToolDefinition {
            name: "dump.inspect".to_string(),
            description: "Inspect a local Switch dump folder (Title ID, exefs NSO0 Build IDs, romfs summary) in read-only mode.".to_string(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "dir": {
                        "type": "string",
                        "description": "Path to the local Switch dump directory."
                    }
                },
                "required": ["dir"],
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "lab.targets".to_string(),
            description: "List available test targets across Android ADB (allowlisted test/dev packages only) and configured Desktop Local sandboxes.".to_string(),
            input_schema: json!({
                "type": "object",
                "properties": {},
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "lab.push_artifact".to_string(),
            description: "Verify a .pnk, .mnmf, or .mncf artifact and stage it into an allowlisted test/dev target sandbox (unconditionally refuses dev.nxnative.android.peanuts).".to_string(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "target": {
                        "type": "string",
                        "description": "Target id (for example android-adb:<serial>:dev.nxnative.android.test.peanuts or desktop-local:<id>)."
                    },
                    "artifact": {
                        "type": "string",
                        "description": "Path to the verified .pnk, .mnmf, or .mncf artifact file."
                    },
                    "dry_run": {
                        "type": "boolean",
                        "description": "When true, validate target and artifact and compute SHA-256 without transferring files."
                    }
                },
                "required": ["target", "artifact"],
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "lab.pull_seeds".to_string(),
            description: "Discover and pull .seed / .keys prewarm files for a Title ID from an allowlisted test/dev target with SHA-256 verification (unconditionally refuses dev.nxnative.android.peanuts).".to_string(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "target": {
                        "type": "string",
                        "description": "Target id (for example android-adb:<serial>:dev.nxnative.android.test.peanuts or desktop-local:<id>)."
                    },
                    "title_id": {
                        "type": "string",
                        "description": "16-hex-character Switch Title ID (for example 0100000000ABC000)."
                    },
                    "out_dir": {
                        "type": "string",
                        "description": "Destination directory for pulled seed files."
                    },
                    "dry_run": {
                        "type": "boolean",
                        "description": "When true, list matching remote seed files without writing locally."
                    }
                },
                "required": ["target", "title_id", "out_dir"],
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "lab.run_smoke".to_string(),
            description: "Run a safe, save-isolated smoke session across one or more aspects on an allowlisted test/dev target (unconditionally refuses dev.nxnative.android.peanuts).".to_string(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "target_id": {
                        "type": "string",
                        "description": "Target id (for example android-adb:<serial>:dev.nxnative.android.test.peanuts or desktop-local:<id>)."
                    },
                    "title_id": {
                        "type": "string",
                        "description": "16-hex-character Switch Title ID (for example 0100000000ABC000)."
                    },
                    "aspects": {
                        "type": "array",
                        "items": { "type": "string" },
                        "description": "Optional list of aspect ratios to test (defaults to [\"16:9\"])."
                    },
                    "seconds": {
                        "type": "integer",
                        "minimum": 1,
                        "maximum": 120,
                        "description": "Optional duration in seconds per aspect (1..=120, default 20)."
                    },
                    "out_dir": {
                        "type": "string",
                        "description": "Optional directory for captured smoke PNG screenshots."
                    },
                    "dry_run": {
                        "type": "boolean",
                        "description": "When true, validate target and return planned smoke commands without launching."
                    }
                },
                "required": ["target_id", "title_id"],
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "check.file".to_string(),
            description: "Check an .mncf cheat file against the mncf/1 specification.".to_string(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "path": {
                        "type": "string",
                        "description": "Path to the .mncf file to validate."
                    }
                },
                "required": ["path"],
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "kit.verify".to_string(),
            description: "Audit a .pnk archive using the pnk/1 verifier (container layout, manifest schema, capabilities, patch-ops/1, compat.toml, module SHA-256 digests, 3-tier trust, and optional dump build resolution).".to_string(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "path": {
                        "type": "string",
                        "description": "Path to the .pnk archive file."
                    },
                    "dump": {
                        "type": "string",
                        "description": "Optional path to a local Switch dump directory to verify build compatibility and shader resolution against."
                    },
                    "trust": {
                        "type": "string",
                        "description": "Optional path to an mncf-keys/1 trust list file (such as trusted.toml) or .pub key file."
                    }
                },
                "required": ["path"],
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "kit.export".to_string(),
            description: "Export a Mistel kit project folder into an unsigned, spec-verified Peanuts .pnk archive with computed canonical module SHA-256 digests.".to_string(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "project_dir": {
                        "type": "string",
                        "description": "Path to the Mistel kit project directory containing kit.toml and module folders."
                    },
                    "output_path": {
                        "type": "string",
                        "description": "Destination file path for the unsigned .pnk archive."
                    },
                    "dry_run": {
                        "type": "boolean",
                        "description": "When true, build and verify the .pnk archive in memory without writing to disk."
                    }
                },
                "required": ["project_dir", "output_path"],
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "kit.diff".to_string(),
            description: "Compute the granular update impact (none, meta, play, content, shaders, code) and module delta between two .pnk archives.".to_string(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "old_path": {
                        "type": "string",
                        "description": "Path to the installed/older .pnk archive."
                    },
                    "new_path": {
                        "type": "string",
                        "description": "Path to the candidate/newer .pnk archive."
                    }
                },
                "required": ["old_path", "new_path"],
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "targets.list".to_string(),
            description: "List registered Mistel target adapters (peanuts, mnmf, mncf) with export and verification capabilities.".to_string(),
            input_schema: json!({
                "type": "object",
                "properties": {},
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "project.init".to_string(),
            description: "Scaffold a zero-game-data mistel-project/1 tree from a local Switch dump folder or with blank=true.".to_string(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "dump_dir": {
                        "type": "string",
                        "description": "Path to the local Switch dump directory (omit when blank=true)."
                    },
                    "output_dir": {
                        "type": "string",
                        "description": "Destination directory for the initialized Mistel project."
                    },
                    "blank": {
                        "type": "boolean",
                        "description": "When true, initialize a starter project without a dump directory."
                    },
                    "title_id": {
                        "type": "string",
                        "description": "Optional 16-hex Switch Title ID."
                    },
                    "name": {
                        "type": "string",
                        "description": "Optional display name for the project."
                    },
                    "targets": {
                        "type": "array",
                        "items": { "type": "string" },
                        "description": "Optional kit target sections to include (defaults to [\"peanuts\"])."
                    },
                    "version": {
                        "type": "string",
                        "description": "Game version label of the dump, for example \"1.0.2\" (defaults to \"1.0.0\")."
                    },
                    "force": {
                        "type": "boolean",
                        "description": "When true, overwrite an existing mistel.toml."
                    }
                },
                "required": ["output_dir"],
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "project.export".to_string(),
            description: "Export a universal Mistel project folder (mistel.toml or legacy kit.toml) to an unsigned, spec-verified target artifact (peanuts .pnk or mnmf .mnmf).".to_string(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "target": {
                        "type": "string",
                        "description": "Target runtime adapter id (for example, \"peanuts\" or \"mnmf\")."
                    },
                    "project_dir": {
                        "type": "string",
                        "description": "Path to the Mistel project directory containing mistel.toml or legacy kit.toml."
                    },
                    "output_path": {
                        "type": "string",
                        "description": "Destination file path for the unsigned exported artifact."
                    },
                    "dry_run": {
                        "type": "boolean",
                        "description": "When true, build and verify the artifact in memory without writing to disk."
                    }
                },
                "required": ["target", "project_dir", "output_path"],
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "artifact.verify".to_string(),
            description: "Inspect and verify a .pnk, .mnmf, or .mncf artifact using the TargetRegistry.".to_string(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "path": {
                        "type": "string",
                        "description": "Path to the .pnk, .mnmf, or .mncf artifact file."
                    },
                    "dump": {
                        "type": "string",
                        "description": "Optional path to a local Switch dump directory."
                    },
                    "trust": {
                        "type": "string",
                        "description": "Optional path to an mncf-keys/1 trust list file or .pub key file."
                    }
                },
                "required": ["path"],
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "display.plan".to_string(),
            description: "Plan runtime-parameterized Native Screen Fill resolution, camera FOV, movie fit rectangle, and optional UI pane re-anchoring from a pnk-display/1 display/screen.toml.".to_string(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "screen_toml_path": {
                        "type": "string",
                        "description": "Path to a pnk-display/1 display/screen.toml file."
                    },
                    "aspect": {
                        "type": "string",
                        "description": "Target display aspect ratio such as \"20:9\", \"16:10\", \"19.5:9\", \"4:3\", \"1:1\", or decimal \"2.222\"."
                    },
                    "mode": {
                        "type": "string",
                        "enum": ["handheld", "docked"],
                        "description": "Optional Switch operation mode selecting the base reference resolution (default: \"handheld\")."
                    },
                    "insets": {
                        "description": "Optional Android normalized safe insets as \"left,top,right,bottom\" or { left, top, right, bottom } (each in 0.0..=0.25).",
                        "oneOf": [
                            { "type": "string" },
                            {
                                "type": "object",
                                "properties": {
                                    "left": { "type": "number" },
                                    "top": { "type": "number" },
                                    "right": { "type": "number" },
                                    "bottom": { "type": "number" }
                                },
                                "additionalProperties": false
                            }
                        ]
                    },
                    "panes_json_path": {
                        "type": "string",
                        "description": "Optional path to a JSON file describing 16:9 UI design panes to re-anchor."
                    },
                    "blyt_path": {
                        "type": "string",
                        "description": "Optional path to a Nintendo .bflyt layout file (or <archive.sarc|.szs>!<member.bflyt>) to extract 16:9 UI design panes."
                    }
                },
                "required": ["screen_toml_path", "aspect"],
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "content.list".to_string(),
            description: "List entries inside a local .msbt, .byml/.bgyml, .sarc/.szs, .json, or .ini file from a user's dump in strictly read-only mode.".to_string(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "path": {
                        "type": "string",
                        "description": "Path to the local content file (or <archive>!<inner> path for SARC/SZS archives)."
                    },
                    "inner": {
                        "type": "string",
                        "description": "Optional inner member path inside a .sarc/.szs archive."
                    }
                },
                "required": ["path"],
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "content.preview".to_string(),
            description: "Dry-run 1..N mistel-content-patch/1 recipe files against a local original file with optional active feature flags, returning key diffs, conflicts, and output SHA-256 without modifying any file on disk.".to_string(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "target": {
                        "type": "string",
                        "description": "Path to the untouched local original file (read-only)."
                    },
                    "recipes": {
                        "type": "array",
                        "items": { "type": "string" },
                        "minItems": 1,
                        "description": "List of paths to mistel-content-patch/1 TOML recipe files."
                    },
                    "features": {
                        "type": "array",
                        "items": { "type": "string" },
                        "description": "Optional active feature flag names (for example, peanuts_online)."
                    },
                    "locale": {
                        "type": "string",
                        "description": "Optional preferred locale for localized recipe entries (default: en)."
                    }
                },
                "required": ["target", "recipes"],
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "profile.check_patches".to_string(),
            description: "Validate profile/patches.toml (patch-ops/1) and optionally verify every offset/pattern rule and expect byte sequence against an untouched local game dump.".to_string(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "project_dir": {
                        "type": "string",
                        "description": "Path to the Mistel or kit project directory containing mistel.toml or kit.toml."
                    },
                    "dump_dir": {
                        "type": "string",
                        "description": "Optional untouched local game dump directory to verify expect bytes against exefs modules."
                    }
                },
                "required": ["project_dir"],
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "recomp.engines".to_string(),
            description: "List registered target recompilation engines (including Peanuts Native), official repositories, and local checkout status.".to_string(),
            input_schema: recomp_env_schema(vec![], vec![]),
        },
        ToolDefinition {
            name: "recomp.connect_engine".to_string(),
            description: "Connect an official target engine repository (clone/pull via git) or link a local engine checkout folder.".to_string(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "engine_id": { "type": "string", "description": "Target engine id (e.g. peanuts)." },
                    "local_path": { "type": "string", "description": "Optional existing local checkout directory to link instead of cloning." },
                    "repo_url": { "type": "string", "description": "Optional git repository URL override." },
                    "branch": { "type": "string", "description": "Optional git branch override." },
                    "target_dir": { "type": "string", "description": "Optional local clone destination folder." },
                    "set_active": { "type": "boolean", "description": "Whether to set this engine active after connecting (default true)." },
                    "dry_run": { "type": "boolean", "description": "When true, plan git commands without modifying disk." }
                },
                "required": ["engine_id"],
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "recomp.doctor".to_string(),
            description: "Check local peanuts-native repo, prod.keys, firmware, Python, nximport_cli, survey scripts, and log_digest readiness.".to_string(),
            input_schema: recomp_env_schema(vec![], vec![]),
        },
        ToolDefinition {
            name: "recomp.build_importer".to_string(),
            description: "Configure and build nximport_cli from <peanuts_repo>/engine/peanuts/import (or dm/peanuts/import) using CMake (MinGW Makefiles on Windows, default generator on Linux/macOS).".to_string(),
            input_schema: recomp_env_schema(
                vec![
                    ("build_dir", json!({ "type": "string", "description": "Optional CMake build directory (defaults to <peanuts_repo>/.build/nximport or peanuts/.build/nximport)." })),
                    ("dry_run", json!({ "type": "boolean", "description": "When true, plan CMake commands without executing them." })),
                ],
                vec![],
            ),
        },
        ToolDefinition {
            name: "recomp.probe".to_string(),
            description: "Probe local Switch containers (.nsp, .xci, update NSPs, DLC) using nximport_cli and return grouped base/update/DLC metadata.".to_string(),
            input_schema: recomp_env_schema(
                vec![(
                    "inputs",
                    json!({ "type": "array", "items": { "type": "string" }, "minItems": 1, "description": "Local .nsp or .xci files to probe." }),
                )],
                vec!["inputs"],
            ),
        },
        ToolDefinition {
            name: "recomp.ingest".to_string(),
            description: "Build a local .nup container from base/update/DLC .nsp/.xci files and extract newest ExeFS modules (and optional firmware fonts) to a local work folder.".to_string(),
            input_schema: recomp_env_schema(
                vec![
                    ("inputs", json!({ "type": "array", "items": { "type": "string" }, "minItems": 1, "description": "Local .nsp, .xci, or .nup files." })),
                    ("out_dir", json!({ "type": "string", "description": "Local work directory for .nup and extracted exefs/ (never inside a kit project)." })),
                    ("base_title_id", json!({ "type": "string", "description": "Optional 16-hex base Title ID." })),
                    ("extract_firmware_fonts", json!({ "type": "boolean", "description": "Extract shared Switch system fonts if firmware is configured." })),
                    ("dry_run", json!({ "type": "boolean", "description": "When true, plan commands without modifying disk." })),
                ],
                vec!["inputs", "out_dir"],
            ),
        },
        ToolDefinition {
            name: "recomp.survey".to_string(),
            description: "Run insn_census.py, nso_syms.py, and loader_census.py on extracted ExeFS modules and generate a bringup checklist.".to_string(),
            input_schema: recomp_env_schema(
                vec![
                    ("work_dir", json!({ "type": "string", "description": "Work folder containing exefs/ (or direct exefs/ folder)." })),
                    ("reference_exefs_dir", json!({ "type": "string", "description": "Optional supported game exefs/ directory to diff SDK imports against." })),
                    ("dry_run", json!({ "type": "boolean", "description": "When true, print commands without running Python tools." })),
                ],
                vec!["work_dir"],
            ),
        },
        ToolDefinition {
            name: "recomp.pack".to_string(),
            description: "Run or plan peanuts_build.py (.nsp/.xci/update/.nup -> Android pack with rewritten code and Vulkan shader library).".to_string(),
            input_schema: recomp_env_schema(
                vec![
                    ("inputs", json!({ "type": "array", "items": { "type": "string" }, "minItems": 1, "description": "Local .nsp/.xci files, .nup file, or dump directory." })),
                    ("nup_out", json!({ "type": "string", "description": "Optional destination path for built .nup." })),
                    ("update_version", json!({ "type": "integer", "description": "Optional CNMT update version number." })),
                    ("any_version", json!({ "type": "boolean", "description": "Allow updates without a registered build row." })),
                    ("code_only", json!({ "type": "boolean", "description": "Pass --code-only to pack_android.py." })),
                    ("dry_run", json!({ "type": "boolean", "description": "When true, plan peanuts_build.py command without running it." })),
                ],
                vec!["inputs"],
            ),
        },
        ToolDefinition {
            name: "recomp.port_update".to_string(),
            description: "Port profile/patches.toml offset sites across two ExeFS builds using nso.py and nso_fnmap.py, verify rules against the new build, and emit a [builds] TOML snippet.".to_string(),
            input_schema: recomp_env_schema(
                vec![
                    ("old_exefs_dir", json!({ "type": "string", "description": "Old game dump directory or exefs/ folder containing main." })),
                    ("new_exefs_dir", json!({ "type": "string", "description": "New game dump directory or exefs/ folder containing main." })),
                    ("project_dir", json!({ "type": "string", "description": "Path to the Mistel or kit project directory." })),
                    ("version_label", json!({ "type": "string", "description": "Optional target game version label for [builds] TOML snippet." })),
                    ("dry_run", json!({ "type": "boolean", "description": "When true, plan nso.py and nso_fnmap.py commands without executing them." })),
                ],
                vec!["old_exefs_dir", "new_exefs_dir", "project_dir"],
            ),
        },
        ToolDefinition {
            name: "recomp.diagnose".to_string(),
            description: "Analyze an Android run log (plus optional logcat and exit info) via log_digest.py --json and synthesize next fix suggestions.".to_string(),
            input_schema: recomp_env_schema(
                vec![
                    ("log_path", json!({ "type": "string", "description": "Path to run .log file, log folder, or bug-report .zip." })),
                    ("logcat_path", json!({ "type": "string", "description": "Optional adb logcat capture file." })),
                    ("exit_info_path", json!({ "type": "string", "description": "Optional last-exit.txt or exit-info file." })),
                    ("tail_lines", json!({ "type": "integer", "description": "Number of tail lines to include (default 20)." })),
                ],
                vec!["log_path"],
            ),
        },
        ToolDefinition {
            name: "recomp.next".to_string(),
            description: "Inspect local toolchain, work folder, and optional kit project to report the exact next bringup stage, CLI command, and MCP tool.".to_string(),
            input_schema: recomp_env_schema(
                vec![
                    ("project_dir", json!({ "type": "string", "description": "Optional kit project folder." })),
                    ("work_dir", json!({ "type": "string", "description": "Optional local recomp work folder." })),
                ],
                vec![],
            ),
        },
        ToolDefinition {
            name: "lab.pull_logs".to_string(),
            description: "Pull logcat and Peanuts runtime logs from an allowlisted test-lab device or sandbox into a local directory (strictly refuses release builds), optionally running recomp.diagnose.".to_string(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "target_id": { "type": "string", "description": "Lab target id from lab.targets." },
                    "out_dir": { "type": "string", "description": "Destination directory for pulled logs." },
                    "title_id": { "type": "string", "description": "Optional 16-hex Switch Title ID to prioritize matching game logs." },
                    "lines": { "type": "integer", "description": "Maximum logcat lines to pull (default 2000)." },
                    "dry_run": { "type": "boolean", "description": "When true, plan commands without writing local log files." },
                    "diagnose": { "type": "boolean", "description": "When true, run recomp.diagnose on pulled logs if an engine repo is configured." }
                },
                "required": ["target_id", "out_dir"],
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "project.info".to_string(),
            description: "Inspect manifest metadata, builds, capabilities, and file tree of a Mistel project.".to_string(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "project_dir": { "type": "string", "description": "Path to Mistel or kit project directory." }
                },
                "required": ["project_dir"],
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "project.validate".to_string(),
            description: "Validate Mistel project tree, zero-game-data contract, patches, runtime profile, and optional display config.".to_string(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "project_dir": { "type": "string", "description": "Path to Mistel or kit project directory." }
                },
                "required": ["project_dir"],
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "project.compat_add_report".to_string(),
            description: "Append a device compatibility report to compat.toml (pnk-compat/1).".to_string(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "project_dir": { "type": "string", "description": "Path to Mistel project directory." },
                    "status": { "type": "string", "description": "Compatibility status (perfect, playable, ingame, menus, boots, broken, working, issues)." },
                    "device": { "type": "string", "description": "Tested device name." },
                    "confidence": { "type": "string", "description": "Optional overall confidence (device-verified, community-tested, experimental)." },
                    "notes": { "type": "string", "description": "Optional device test notes." },
                    "game_version": { "type": "string", "description": "Optional tested game version label." },
                    "fps": { "type": "number", "description": "Optional observed average FPS." },
                    "driver": { "type": "string", "description": "Optional GPU driver name." }
                },
                "required": ["project_dir", "status", "device"],
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "profile.show".to_string(),
            description: "Read profile/runtime.toml and profile/game.tsv configuration from a Mistel project.".to_string(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "project_dir": { "type": "string", "description": "Path to Mistel project directory." }
                },
                "required": ["project_dir"],
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "profile.set".to_string(),
            description: "Update a key in profile/runtime.toml atomically (for example memory.mem_mode, engine.family, policies.host.spin_budget_us).".to_string(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "project_dir": { "type": "string", "description": "Path to Mistel project directory." },
                    "key": { "type": "string", "description": "Dotted configuration key to update." },
                    "value": { "type": "string", "description": "New scalar value (pass 'none' or empty string to clear optional fields)." }
                },
                "required": ["project_dir", "key", "value"],
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "patches.add_op".to_string(),
            description: "Append a typed [[op]] block to profile/patches.toml, validate patch-ops/1 syntax, and check against optional dump.".to_string(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "project_dir": { "type": "string", "description": "Path to Mistel project directory." },
                    "name": { "type": "string", "description": "Typed op name (nop, ret_const, mov_imm, fmov_const, branch_skip, fps_interval, fps_step, aspect_float, drs_bound, obs_anchor, engine_rule)." },
                    "offset": { "type": "string", "description": "Hex offset site (for example 0x1040)." },
                    "bytes": { "type": "string", "description": "Hex patch bytes (for example 1F2003D5)." },
                    "module": { "type": "string", "description": "Target ExeFS module name (default main)." },
                    "expect": { "type": "string", "description": "Optional expected original hex bytes at offset." },
                    "id": { "type": "string", "description": "Optional operation id." },
                    "dump_dir": { "type": "string", "description": "Optional local Switch dump directory to verify against." }
                },
                "required": ["project_dir", "name", "offset", "bytes"],
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "kit.fps_preview".to_string(),
            description: "Validate and preview Custom FPS settings ([pacing] and [policies.host]) for a Mistel project without writing.".to_string(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "project_dir": { "type": "string", "description": "Path to Mistel project directory." },
                    "config": { "type": "object", "description": "FpsConfigDoc JSON payload." },
                    "dump_dir": { "type": "string", "description": "Optional local Switch dump directory to check patches against." }
                },
                "required": ["project_dir", "config"],
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "kit.fps_save".to_string(),
            description: "Validate and save Custom FPS settings atomically using round-trip-preserving TOML editing.".to_string(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "project_dir": { "type": "string", "description": "Path to Mistel project directory." },
                    "config": { "type": "object", "description": "FpsConfigDoc JSON payload." },
                    "dump_dir": { "type": "string", "description": "Optional local Switch dump directory to check patches against." }
                },
                "required": ["project_dir", "config"],
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "kit.options_preview".to_string(),
            description: "Validate and preview player options, driver rules, display policies, and optional GPU/driver rule matches.".to_string(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "project_dir": { "type": "string", "description": "Path to Mistel project directory." },
                    "config": { "type": "object", "description": "OptionsWorkflowDoc JSON payload." },
                    "gpu": { "type": "string", "description": "Optional target GPU name for driver rule preview." },
                    "driver": { "type": "string", "description": "Optional target driver name for driver rule preview." }
                },
                "required": ["project_dir", "config"],
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "kit.options_save".to_string(),
            description: "Validate and save [[options]], [[driver_rules]], and GPU policy settings atomically.".to_string(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "project_dir": { "type": "string", "description": "Path to Mistel project directory." },
                    "config": { "type": "object", "description": "OptionsWorkflowDoc JSON payload." }
                },
                "required": ["project_dir", "config"],
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "kit.compat_features".to_string(),
            description: "Derive recommended CompatFeatures values from a kit project and report mismatches against compat.toml.".to_string(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "project_dir": { "type": "string", "description": "Path to Mistel project directory." }
                },
                "required": ["project_dir"],
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "display.edit_preview".to_string(),
            description: "Validate and preview display/screen.toml (pnk-display/1) edits using round-trip-preserving TOML editing without writing.".to_string(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "project_dir": { "type": "string", "description": "Path to Mistel project directory." },
                    "config": { "type": "object", "description": "ScreenConfigDoc JSON payload." },
                    "aspect": { "type": "string", "description": "Optional preview aspect ratio (default 20:9)." },
                    "mode": { "type": "string", "enum": ["handheld", "docked"], "description": "Optional operation mode." }
                },
                "required": ["project_dir", "config"],
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "display.edit_save".to_string(),
            description: "Validate and atomically save display/screen.toml, optional [display_defaults], and capabilities.native_screen_fill.".to_string(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "project_dir": { "type": "string", "description": "Path to Mistel project directory." },
                    "config": { "type": "object", "description": "ScreenConfigDoc JSON payload." },
                    "aspect": { "type": "string", "description": "Optional preview aspect ratio (default 20:9)." },
                    "mode": { "type": "string", "enum": ["handheld", "docked"], "description": "Optional operation mode." }
                },
                "required": ["project_dir", "config"],
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "display.aspect_patch_preview".to_string(),
            description: "Validate and preview a Build-ID-bound aspect_float patch op with alignment, original-word, and overlap checks.".to_string(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "project_dir": { "type": "string", "description": "Path to Mistel project directory." },
                    "draft": { "type": "object", "description": "AspectPatchDraft JSON payload." },
                    "dump_dir": { "type": "string", "description": "Optional local Switch dump directory." }
                },
                "required": ["project_dir", "draft"],
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "display.aspect_patch_save".to_string(),
            description: "Validate and atomically upsert a Build-ID-bound aspect_float patch op into profile/patches.toml.".to_string(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "project_dir": { "type": "string", "description": "Path to Mistel project directory." },
                    "draft": { "type": "object", "description": "AspectPatchDraft JSON payload." },
                    "dump_dir": { "type": "string", "description": "Optional local Switch dump directory." }
                },
                "required": ["project_dir", "draft"],
                "additionalProperties": false
            }),
        },
    ];
    debug_assert!(tools.iter().all(|t| !is_forbidden_tool_name(&t.name)));
    tools
}

fn recomp_env_schema(extra: Vec<(&str, Value)>, required: Vec<&str>) -> Value {
    let mut props = serde_json::Map::new();
    for (name, val) in extra {
        props.insert(name.to_string(), val);
    }
    for (k, desc) in [
        ("engine", "Optional active engine id override (e.g. peanuts)."),
        ("peanuts_repo", "Optional local peanuts-native checkout path."),
        ("prod_keys", "Optional local prod.keys file path (never exported or logged)."),
        ("firmware", "Optional local Switch firmware folder or .zip."),
        ("python", "Optional Python interpreter override."),
        ("nximport_cli", "Optional nximport_cli binary override."),
    ] {
        props.insert(k.to_string(), json!({ "type": "string", "description": desc }));
    }
    json!({
        "type": "object",
        "properties": Value::Object(props),
        "required": required,
        "additionalProperties": false
    })
}

const DESKTOP_APP_CONFIG_ID: &str = "io.github.davdxpx.mistel";

fn pick_config_subdir(base: &Path) -> PathBuf {
    let desktop = base.join(DESKTOP_APP_CONFIG_ID);
    let legacy = base.join("mistel");
    if !desktop.join("recomp-env.toml").is_file() && legacy.join("recomp-env.toml").is_file() {
        return legacy;
    }
    desktop
}

fn resolve_agent_config_dir_with(
    mistel_cfg: Option<&std::ffi::OsStr>,
    appdata: Option<&std::ffi::OsStr>,
    xdg: Option<&std::ffi::OsStr>,
    home: Option<&std::ffi::OsStr>,
) -> PathBuf {
    if let Some(p) = mistel_cfg.filter(|s| !s.is_empty()) {
        return PathBuf::from(p);
    }
    if let Some(p) = appdata.filter(|s| !s.is_empty()) {
        return pick_config_subdir(Path::new(p));
    }
    if let Some(p) = xdg.filter(|s| !s.is_empty()) {
        return pick_config_subdir(Path::new(p));
    }
    if let Some(p) = home.filter(|s| !s.is_empty()) {
        return pick_config_subdir(&PathBuf::from(p).join(".config"));
    }
    std::env::temp_dir().join("mistel")
}

fn resolve_agent_config_dir() -> PathBuf {
    let mistel_cfg = std::env::var_os("MISTEL_CONFIG_DIR");
    let appdata = std::env::var_os("APPDATA");
    let xdg = std::env::var_os("XDG_CONFIG_HOME");
    let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE"));
    resolve_agent_config_dir_with(mistel_cfg.as_deref(), appdata.as_deref(), xdg.as_deref(), home.as_deref())
}

fn resolve_agent_engines_dir(config_dir: &Path) -> PathBuf {
    if let Some(p) = std::env::var_os("MISTEL_ENGINES_DIR").filter(|s| !s.is_empty()) {
        return PathBuf::from(p);
    }
    config_dir.join("engines")
}

fn recomp_env_from_args(args: &Value) -> std::result::Result<RecompEnvConfig, ToolError> {
    let base = recomp::load_recomp_env(&resolve_agent_config_dir()).unwrap_or_default();
    let over = RecompEnvConfig {
        active_engine: optional_string(args, "engine")?.map(str::to_string),
        peanuts_repo: optional_string(args, "peanuts_repo")?.map(str::to_string),
        prod_keys: optional_string(args, "prod_keys")?.map(str::to_string),
        firmware: optional_string(args, "firmware")?.map(str::to_string),
        python: optional_string(args, "python")?.map(str::to_string),
        nximport_cli: optional_string(args, "nximport_cli")?.map(str::to_string),
        work_root: None,
        toolchain_dir: None,
        engines: BTreeMap::new(),
    };
    Ok(recomp::merge_env(&base, Some(&over)))
}

fn required_string<'a>(args: &'a Value, field: &str) -> std::result::Result<&'a str, ToolError> {
    let obj =
        args.as_object().ok_or_else(|| ToolError::InvalidArguments("tool arguments must be a JSON object".into()))?;
    let val = obj
        .get(field)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| ToolError::InvalidArguments(format!("missing required non-empty string field {field:?}")))?;
    Ok(val)
}

fn optional_string<'a>(args: &'a Value, field: &str) -> std::result::Result<Option<&'a str>, ToolError> {
    let obj =
        args.as_object().ok_or_else(|| ToolError::InvalidArguments("tool arguments must be a JSON object".into()))?;
    match obj.get(field) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => {
            let trimmed = s.trim();
            if trimmed.is_empty() {
                Ok(None)
            } else {
                Ok(Some(trimmed))
            }
        }
        Some(_) => Err(ToolError::InvalidArguments(format!("field {field:?} must be a string"))),
    }
}

fn optional_bool(args: &Value, field: &str, default: bool) -> std::result::Result<bool, ToolError> {
    let obj =
        args.as_object().ok_or_else(|| ToolError::InvalidArguments("tool arguments must be a JSON object".into()))?;
    match obj.get(field) {
        None | Some(Value::Null) => Ok(default),
        Some(Value::Bool(b)) => Ok(*b),
        Some(_) => Err(ToolError::InvalidArguments(format!("field {field:?} must be a boolean"))),
    }
}

fn optional_u32(args: &Value, field: &str, default: u32) -> std::result::Result<u32, ToolError> {
    let obj =
        args.as_object().ok_or_else(|| ToolError::InvalidArguments("tool arguments must be a JSON object".into()))?;
    match obj.get(field) {
        None | Some(Value::Null) => Ok(default),
        Some(Value::Number(n)) => {
            n.as_u64().and_then(|v| u32::try_from(v).ok()).filter(|&v| v >= 1).ok_or_else(|| {
                ToolError::InvalidArguments(format!("field {field:?} must be a positive 32-bit integer"))
            })
        }
        Some(_) => Err(ToolError::InvalidArguments(format!("field {field:?} must be an integer"))),
    }
}

fn optional_insets(args: &Value, field: &str) -> std::result::Result<SafeInsets, ToolError> {
    let obj =
        args.as_object().ok_or_else(|| ToolError::InvalidArguments("tool arguments must be a JSON object".into()))?;
    match obj.get(field) {
        None | Some(Value::Null) => Ok(SafeInsets::default()),
        Some(Value::String(s)) => {
            let trimmed = s.trim();
            if trimmed.is_empty() {
                Ok(SafeInsets::default())
            } else {
                SafeInsets::parse_csv(trimmed).map_err(|e| ToolError::InvalidArguments(e.to_string()))
            }
        }
        Some(Value::Object(_)) => {
            let insets: SafeInsets = serde_json::from_value(obj[field].clone())
                .map_err(|e| ToolError::InvalidArguments(format!("invalid {field:?} object: {e}")))?;
            insets.validate().map_err(|e| ToolError::InvalidArguments(e.to_string()))?;
            Ok(insets)
        }
        Some(_) => Err(ToolError::InvalidArguments(format!(
            "field {field:?} must be a \"left,top,right,bottom\" string or an insets object"
        ))),
    }
}

fn required_string_list(args: &Value, field: &str) -> std::result::Result<Vec<String>, ToolError> {
    let obj =
        args.as_object().ok_or_else(|| ToolError::InvalidArguments("tool arguments must be a JSON object".into()))?;
    let arr = obj
        .get(field)
        .and_then(Value::as_array)
        .ok_or_else(|| ToolError::InvalidArguments(format!("missing required string array field {field:?}")))?;
    if arr.is_empty() {
        return Err(ToolError::InvalidArguments(format!("field {field:?} must contain at least one item")));
    }
    let mut out = Vec::with_capacity(arr.len());
    for item in arr {
        let s =
            item.as_str().map(str::trim).filter(|s| !s.is_empty()).ok_or_else(|| {
                ToolError::InvalidArguments(format!("field {field:?} must contain non-empty strings"))
            })?;
        out.push(s.to_string());
    }
    Ok(out)
}

fn optional_string_list(args: &Value, field: &str) -> std::result::Result<Vec<String>, ToolError> {
    let obj =
        args.as_object().ok_or_else(|| ToolError::InvalidArguments("tool arguments must be a JSON object".into()))?;
    match obj.get(field) {
        None | Some(Value::Null) => Ok(Vec::new()),
        Some(Value::Array(arr)) => {
            let mut out = Vec::with_capacity(arr.len());
            for item in arr {
                let s = item.as_str().map(str::trim).filter(|s| !s.is_empty()).ok_or_else(|| {
                    ToolError::InvalidArguments(format!("field {field:?} must contain non-empty strings"))
                })?;
                out.push(s.to_string());
            }
            Ok(out)
        }
        Some(_) => Err(ToolError::InvalidArguments(format!("field {field:?} must be an array of strings"))),
    }
}

/// Dispatches a unified JSON tool call.
pub fn call_tool(ctx: &AgentContext, name: &str, args: Value) -> std::result::Result<Value, ToolError> {
    if is_forbidden_tool_name(name) {
        return Err(ToolError::Forbidden(format!(
            "tool {name:?} is disabled by security policy: signing and private key access require human confirmation"
        )));
    }

    match name {
        "dump.inspect" => {
            let dir = required_string(&args, "dir")?;
            let report = dump::inspect_dump(Path::new(dir)).map_err(|e| ToolError::Execution(e.to_string()))?;
            serde_json::to_value(report).map_err(|e| ToolError::Execution(e.to_string()))
        }
        "lab.targets" => {
            if !args.is_null() && !args.is_object() {
                return Err(ToolError::InvalidArguments("tool arguments must be a JSON object".into()));
            }
            let report = ctx.lab.discover();
            serde_json::to_value(report).map_err(|e| ToolError::Execution(e.to_string()))
        }
        "lab.push_artifact" => {
            let target = required_string(&args, "target")?;
            let artifact = required_string(&args, "artifact")?;
            let dry_run = optional_bool(&args, "dry_run", false)?;
            let report = ctx
                .lab
                .push_artifact(target, Path::new(artifact), dry_run)
                .map_err(|e| ToolError::Execution(e.to_string()))?;
            serde_json::to_value(report).map_err(|e| ToolError::Execution(e.to_string()))
        }
        "lab.pull_seeds" => {
            let target = required_string(&args, "target")?;
            let title_id = required_string(&args, "title_id")?;
            let out_dir = required_string(&args, "out_dir")?;
            let dry_run = optional_bool(&args, "dry_run", false)?;
            let report = ctx
                .lab
                .pull_seeds(target, title_id, Path::new(out_dir), dry_run)
                .map_err(|e| ToolError::Execution(e.to_string()))?;
            serde_json::to_value(report).map_err(|e| ToolError::Execution(e.to_string()))
        }
        "lab.run_smoke" => {
            let target_id = required_string(&args, "target_id")?;
            let title_id = required_string(&args, "title_id")?;
            let aspects = optional_string_list(&args, "aspects")?;
            let seconds = optional_u32(&args, "seconds", 20)?;
            let out_dir = optional_string(&args, "out_dir")?.map(PathBuf::from);
            let dry_run = optional_bool(&args, "dry_run", false)?;
            let report = ctx
                .lab
                .run_smoke(
                    target_id,
                    &SmokeOptions { title_id: title_id.to_string(), aspects, seconds, out_dir, dry_run },
                )
                .map_err(|e| ToolError::Execution(e.to_string()))?;
            serde_json::to_value(report).map_err(|e| ToolError::Execution(e.to_string()))
        }
        "check.file" => {
            let path = required_string(&args, "path")?;
            let (ok, lines) =
                check::check(Path::new(path), &[], None).map_err(|e| ToolError::Execution(e.to_string()))?;
            let report = CheckFileReport { ok, path: path.to_string(), lines };
            serde_json::to_value(report).map_err(|e| ToolError::Execution(e.to_string()))
        }
        "kit.verify" => {
            let path = required_string(&args, "path")?;
            let dump = optional_string(&args, "dump")?;
            let trust_path = optional_string(&args, "trust")?;
            let trust = match trust_path {
                Some(p) => Some(
                    kit_verify::load_trust_list_file(Path::new(p)).map_err(|e| ToolError::Execution(e.to_string()))?,
                ),
                None => None,
            };
            let report = kit_verify::verify_kit_file(Path::new(path), dump.map(Path::new), trust.as_ref())
                .map_err(|e| ToolError::Execution(e.to_string()))?;
            serde_json::to_value(report).map_err(|e| ToolError::Execution(e.to_string()))
        }
        "kit.export" => {
            let project_dir = required_string(&args, "project_dir")?;
            let output_path = required_string(&args, "output_path")?;
            let dry_run = optional_bool(&args, "dry_run", false)?;
            let report = kit_export::export_peanuts_kit(
                Path::new(project_dir),
                Path::new(output_path),
                ExportOptions { dry_run },
            )
            .map_err(|e| ToolError::Execution(e.to_string()))?;
            serde_json::to_value(report).map_err(|e| ToolError::Execution(e.to_string()))
        }
        "kit.diff" => {
            let old_path = required_string(&args, "old_path")?;
            let new_path = required_string(&args, "new_path")?;
            let report = kit_verify::diff_kits(Path::new(old_path), Path::new(new_path))
                .map_err(|e| ToolError::Execution(e.to_string()))?;
            serde_json::to_value(report).map_err(|e| ToolError::Execution(e.to_string()))
        }
        "targets.list" => {
            if !args.is_null() && !args.is_object() {
                return Err(ToolError::InvalidArguments("tool arguments must be a JSON object".into()));
            }
            let targets = ctx.targets.list_targets();
            Ok(json!({ "targets": targets }))
        }
        "project.init" => {
            let output_dir = required_string(&args, "output_dir")?;
            let blank = optional_bool(&args, "blank", false)?;
            let name = optional_string(&args, "name")?.map(str::to_string);
            let title_id = optional_string(&args, "title_id")?.map(str::to_string);
            let targets = optional_string_list(&args, "targets")?;
            let version = optional_string(&args, "version")?.map(str::to_string);
            let force = optional_bool(&args, "force", false)?;
            let opts = ProjectInitOptions { name, title_id, targets, version, force };
            let report = if blank {
                project::init_blank(Path::new(output_dir), &opts)
            } else {
                let dump_dir = required_string(&args, "dump_dir")?;
                project::init_from_dump(Path::new(dump_dir), Path::new(output_dir), &opts)
            }
            .map_err(|e| ToolError::Execution(e.to_string()))?;
            serde_json::to_value(report).map_err(|e| ToolError::Execution(e.to_string()))
        }
        "project.export" => {
            let target = required_string(&args, "target")?;
            let project_dir = required_string(&args, "project_dir")?;
            let output_path = required_string(&args, "output_path")?;
            let dry_run = optional_bool(&args, "dry_run", false)?;
            let report = ctx
                .targets
                .export(target, Path::new(project_dir), Path::new(output_path), dry_run)
                .map_err(|e| ToolError::Execution(e.to_string()))?;
            serde_json::to_value(report).map_err(|e| ToolError::Execution(e.to_string()))
        }
        "artifact.verify" => {
            let path = required_string(&args, "path")?;
            let dump = optional_string(&args, "dump")?;
            let trust_path = optional_string(&args, "trust")?;
            let trust = match trust_path {
                Some(p) => Some(
                    kit_verify::load_trust_list_file(Path::new(p)).map_err(|e| ToolError::Execution(e.to_string()))?,
                ),
                None => None,
            };
            let report = ctx
                .targets
                .verify_artifact(Path::new(path), dump.map(Path::new), trust.as_ref())
                .map_err(|e| ToolError::Execution(e.to_string()))?;
            serde_json::to_value(report).map_err(|e| ToolError::Execution(e.to_string()))
        }
        "display.plan" => {
            let screen_toml_path = required_string(&args, "screen_toml_path")?;
            let aspect = required_string(&args, "aspect")?;
            let mode = match optional_string(&args, "mode")? {
                Some(m) => OperationMode::parse(m).map_err(|e| ToolError::InvalidArguments(e.to_string()))?,
                None => OperationMode::Handheld,
            };
            let insets = optional_insets(&args, "insets")?;
            let panes_json_path = optional_string(&args, "panes_json_path")?;
            let blyt_path = optional_string(&args, "blyt_path")?;
            if panes_json_path.is_some() && blyt_path.is_some() {
                return Err(ToolError::InvalidArguments(
                    "specify either panes_json_path or blyt_path, not both".into(),
                ));
            }
            let report = display_plan::plan_display_from_files(
                Path::new(screen_toml_path),
                aspect,
                mode,
                insets,
                panes_json_path.map(Path::new),
                blyt_path.map(Path::new),
            )
            .map_err(|e| ToolError::Execution(e.to_string()))?;
            serde_json::to_value(report).map_err(|e| ToolError::Execution(e.to_string()))
        }
        "content.list" => {
            let path = required_string(&args, "path")?;
            let inner = optional_string(&args, "inner")?;
            let report = content_patch::list_content_file(Path::new(path), inner)
                .map_err(|e| ToolError::Execution(e.to_string()))?;
            serde_json::to_value(report).map_err(|e| ToolError::Execution(e.to_string()))
        }
        "content.preview" => {
            let target = required_string(&args, "target")?;
            let recipes: Vec<PathBuf> =
                required_string_list(&args, "recipes")?.into_iter().map(PathBuf::from).collect();
            let features = optional_string_list(&args, "features")?;
            let locale = optional_string(&args, "locale")?.unwrap_or("en").to_string();
            let mut opts = MergeOptions::with_features(features);
            opts.locale = locale;
            let report = content_patch::preview_content_recipes(Path::new(target), &recipes, &opts)
                .map_err(|e| ToolError::Execution(e.to_string()))?;
            serde_json::to_value(report).map_err(|e| ToolError::Execution(e.to_string()))
        }
        "profile.check_patches" => {
            let project_dir = required_string(&args, "project_dir")?;
            let dump_dir = optional_string(&args, "dump_dir")?;
            let report = profile_edit::load_and_check_patches(Path::new(project_dir), dump_dir.map(Path::new))
                .map_err(|e| ToolError::Execution(e.to_string()))?;
            serde_json::to_value(report).map_err(|e| ToolError::Execution(e.to_string()))
        }
        "recomp.engines" => {
            let cfg = recomp_env_from_args(&args)?;
            let cfg_dir = resolve_agent_config_dir();
            let engines_dir = resolve_agent_engines_dir(&cfg_dir);
            let report = recomp::list_engines(&cfg, &engines_dir);
            serde_json::to_value(report).map_err(|e| ToolError::Execution(e.to_string()))
        }
        "recomp.connect_engine" => {
            let cfg_dir = resolve_agent_config_dir();
            let engines_dir = resolve_agent_engines_dir(&cfg_dir);
            let engine_id = required_string(&args, "engine_id")?.to_string();
            let local_path = optional_string(&args, "local_path")?.map(PathBuf::from);
            let repo_url = optional_string(&args, "repo_url")?.map(str::to_string);
            let branch = optional_string(&args, "branch")?.map(str::to_string);
            let target_dir = optional_string(&args, "target_dir")?.map(PathBuf::from);
            let set_active = optional_bool(&args, "set_active", true)?;
            let dry_run = optional_bool(&args, "dry_run", false)?;
            let report = recomp::recomp_connect_engine(
                &cfg_dir,
                &engines_dir,
                &ConnectEngineOptions { engine_id, local_path, repo_url, branch, target_dir, set_active, dry_run },
                &SystemRecompRunner,
            )
            .map_err(|e| ToolError::Execution(e.to_string()))?;
            serde_json::to_value(report).map_err(|e| ToolError::Execution(e.to_string()))
        }
        "recomp.doctor" => {
            let cfg = recomp_env_from_args(&args)?;
            let report = recomp::recomp_doctor(&cfg);
            serde_json::to_value(report).map_err(|e| ToolError::Execution(e.to_string()))
        }
        "recomp.build_importer" => {
            let cfg = recomp_env_from_args(&args)?;
            let build_dir = optional_string(&args, "build_dir")?.map(PathBuf::from);
            let dry_run = optional_bool(&args, "dry_run", false)?;
            let report = recomp::recomp_build_importer(
                &cfg,
                &RecompBuildImporterOptions { build_dir, dry_run },
                &SystemRecompRunner,
            )
            .map_err(|e| ToolError::Execution(e.to_string()))?;
            serde_json::to_value(report).map_err(|e| ToolError::Execution(e.to_string()))
        }
        "recomp.probe" => {
            let cfg = recomp_env_from_args(&args)?;
            let inputs: Vec<PathBuf> = required_string_list(&args, "inputs")?.into_iter().map(PathBuf::from).collect();
            let report = recomp::recomp_probe(&cfg, &inputs, &SystemRecompRunner)
                .map_err(|e| ToolError::Execution(e.to_string()))?;
            serde_json::to_value(report).map_err(|e| ToolError::Execution(e.to_string()))
        }
        "recomp.ingest" => {
            let cfg = recomp_env_from_args(&args)?;
            let inputs: Vec<PathBuf> = required_string_list(&args, "inputs")?.into_iter().map(PathBuf::from).collect();
            let out_dir = PathBuf::from(required_string(&args, "out_dir")?);
            let base_title_id = optional_string(&args, "base_title_id")?.map(str::to_string);
            let extract_firmware_fonts = optional_bool(&args, "extract_firmware_fonts", false)?;
            let dry_run = optional_bool(&args, "dry_run", false)?;
            let report = recomp::recomp_ingest(
                &cfg,
                &RecompIngestOptions { inputs, out_dir, base_title_id, extract_firmware_fonts, dry_run },
                &SystemRecompRunner,
            )
            .map_err(|e| ToolError::Execution(e.to_string()))?;
            serde_json::to_value(report).map_err(|e| ToolError::Execution(e.to_string()))
        }
        "recomp.survey" => {
            let cfg = recomp_env_from_args(&args)?;
            let work_or_exefs_dir = PathBuf::from(required_string(&args, "work_dir")?);
            let reference_exefs_dir = optional_string(&args, "reference_exefs_dir")?.map(PathBuf::from);
            let dry_run = optional_bool(&args, "dry_run", false)?;
            let report = recomp::recomp_survey(
                &cfg,
                &RecompSurveyOptions { work_or_exefs_dir, reference_exefs_dir, dry_run },
                &SystemRecompRunner,
            )
            .map_err(|e| ToolError::Execution(e.to_string()))?;
            serde_json::to_value(report).map_err(|e| ToolError::Execution(e.to_string()))
        }
        "recomp.pack" => {
            let cfg = recomp_env_from_args(&args)?;
            let inputs: Vec<PathBuf> = required_string_list(&args, "inputs")?.into_iter().map(PathBuf::from).collect();
            let nup_out = optional_string(&args, "nup_out")?.map(PathBuf::from);
            let update_version = match args.as_object().and_then(|o| o.get("update_version")) {
                None | Some(Value::Null) => None,
                Some(Value::Number(n)) => n
                    .as_u64()
                    .and_then(|v| u32::try_from(v).ok())
                    .ok_or_else(|| ToolError::InvalidArguments("field \"update_version\" must be u32".into()))
                    .map(Some)?,
                Some(_) => return Err(ToolError::InvalidArguments("field \"update_version\" must be integer".into())),
            };
            let any_version = optional_bool(&args, "any_version", false)?;
            let code_only = optional_bool(&args, "code_only", false)?;
            let dry_run = optional_bool(&args, "dry_run", false)?;
            let report = recomp::recomp_pack(
                &cfg,
                &RecompPackOptions { inputs, nup_out, update_version, any_version, code_only, dry_run },
                &SystemRecompRunner,
            )
            .map_err(|e| ToolError::Execution(e.to_string()))?;
            serde_json::to_value(report).map_err(|e| ToolError::Execution(e.to_string()))
        }
        "recomp.port_update" => {
            let cfg = recomp_env_from_args(&args)?;
            let old_exefs_dir = PathBuf::from(required_string(&args, "old_exefs_dir")?);
            let new_exefs_dir = PathBuf::from(required_string(&args, "new_exefs_dir")?);
            let project_dir = PathBuf::from(required_string(&args, "project_dir")?);
            let version_label = optional_string(&args, "version_label")?.map(str::to_string);
            let dry_run = optional_bool(&args, "dry_run", false)?;
            let report = recomp::recomp_port_update(
                &cfg,
                &RecompPortUpdateOptions { old_exefs_dir, new_exefs_dir, project_dir, version_label, dry_run },
                &SystemRecompRunner,
            )
            .map_err(|e| ToolError::Execution(e.to_string()))?;
            serde_json::to_value(report).map_err(|e| ToolError::Execution(e.to_string()))
        }
        "recomp.diagnose" => {
            let cfg = recomp_env_from_args(&args)?;
            let log_path = PathBuf::from(required_string(&args, "log_path")?);
            let logcat_path = optional_string(&args, "logcat_path")?.map(PathBuf::from);
            let exit_info_path = optional_string(&args, "exit_info_path")?.map(PathBuf::from);
            let tail_lines = optional_u32(&args, "tail_lines", 20)?;
            let report = recomp::recomp_diagnose(
                &cfg,
                &RecompDiagnoseOptions { log_path, logcat_path, exit_info_path, tail_lines },
                &SystemRecompRunner,
            )
            .map_err(|e| ToolError::Execution(e.to_string()))?;
            serde_json::to_value(report).map_err(|e| ToolError::Execution(e.to_string()))
        }
        "recomp.next" => {
            let cfg = recomp_env_from_args(&args)?;
            let project_dir = optional_string(&args, "project_dir")?.map(PathBuf::from);
            let work_dir = optional_string(&args, "work_dir")?.map(PathBuf::from);
            let report = recomp::recomp_next(&cfg, project_dir.as_deref(), work_dir.as_deref());
            serde_json::to_value(report).map_err(|e| ToolError::Execution(e.to_string()))
        }
        "lab.pull_logs" => {
            let target = required_string(&args, "target_id")?;
            let out_dir = PathBuf::from(required_string(&args, "out_dir")?);
            let title_id = optional_string(&args, "title_id")?;
            let lines = optional_u32(&args, "lines", 2000)?;
            let dry_run = optional_bool(&args, "dry_run", false)?;
            let diagnose = optional_bool(&args, "diagnose", false)?;
            let report = ctx
                .lab
                .pull_logs(target, title_id, &out_dir, lines, dry_run)
                .map_err(|e| ToolError::Execution(e.to_string()))?;
            let mut val = serde_json::to_value(&report).map_err(|e| ToolError::Execution(e.to_string()))?;
            if diagnose && !dry_run {
                if let Some(log_path) = report.game_log_path.as_deref().or(report.logcat_path.as_deref()) {
                    let cfg = RecompEnvConfig::default();
                    let diag = recomp::recomp_diagnose(
                        &cfg,
                        &RecompDiagnoseOptions {
                            log_path: PathBuf::from(log_path),
                            logcat_path: report.logcat_path.as_deref().map(PathBuf::from),
                            exit_info_path: None,
                            tail_lines: 40,
                        },
                        &SystemRecompRunner,
                    );
                    if let Ok(d) = diag {
                        if let Some(obj) = val.as_object_mut() {
                            obj.insert("diagnosis".to_string(), serde_json::to_value(d).unwrap_or(Value::Null));
                        }
                    }
                }
            }
            Ok(val)
        }
        "project.info" => {
            let proj_dir = PathBuf::from(required_string(&args, "project_dir")?);
            let tree = project::validate_project_tree(&proj_dir).map_err(|e| ToolError::Execution(e.to_string()))?;
            let total_bytes: usize = tree.files.values().map(Vec::len).sum();
            let file_list: Vec<&String> = tree.files.keys().collect();
            let mut targets = Vec::new();
            if tree.project.peanuts.is_some() {
                targets.push("peanuts");
            }
            if tree.project.mnmf.is_some() {
                targets.push("mnmf");
            }
            Ok(json!({
                "ok": true,
                "projectDir": proj_dir.display().to_string(),
                "format": tree.project.source_format.as_str(),
                "id": tree.project.id,
                "titleId": tree.project.title_id,
                "name": tree.project.name,
                "version": tree.project.version,
                "game": tree.project.game,
                "targets": targets,
                "builds": tree.project.builds,
                "capabilities": tree.project.capabilities,
                "files": file_list,
                "fileCount": tree.files.len(),
                "totalBytes": total_bytes,
            }))
        }
        "project.validate" => {
            let proj_dir = PathBuf::from(required_string(&args, "project_dir")?);
            let tree = project::validate_project_tree(&proj_dir).map_err(|e| ToolError::Execution(e.to_string()))?;
            let total_bytes: usize = tree.files.values().map(Vec::len).sum();
            let mut issues = Vec::<String>::new();
            if let Ok(p) = profile_edit::load_and_check_patches(&proj_dir, None) {
                if let Some(err) = p.parse_error {
                    issues.push(format!("profile/patches.toml: {err}"));
                }
            }
            if let Err(e) = profile_edit::load_runtime_profile(&proj_dir) {
                issues.push(format!("profile/runtime.toml: {e}"));
            }
            let screen = proj_dir.join("display").join("screen.toml");
            if screen.is_file() {
                if let Err(e) = display_plan::plan_display_from_files(
                    &screen,
                    "16:9",
                    OperationMode::Docked,
                    SafeInsets::default(),
                    None,
                    None,
                ) {
                    issues.push(format!("display/screen.toml: {e}"));
                }
            }
            let ok = issues.is_empty();
            Ok(json!({
                "ok": ok,
                "projectDir": proj_dir.display().to_string(),
                "titleId": tree.project.title_id,
                "fileCount": tree.files.len(),
                "totalBytes": total_bytes,
                "issues": issues,
            }))
        }
        "project.compat_add_report" => {
            let proj_dir = PathBuf::from(required_string(&args, "project_dir")?);
            let raw_status = required_string(&args, "status")?;
            let device = required_string(&args, "device")?;
            let mapped_status = match raw_status.trim().to_ascii_lowercase().as_str() {
                "working" => "playable",
                "issues" => "ingame",
                _ => raw_status.trim(),
            };
            let game_version = optional_string(&args, "game_version")?.unwrap_or("1.0.0").to_string();
            let driver = optional_string(&args, "driver")?.map(str::to_string);
            let notes = optional_string(&args, "notes")?.map(str::trim).filter(|s| !s.is_empty()).map(str::to_string);
            let fps_avg = args.as_object().and_then(|o| o.get("fps")).and_then(Value::as_f64);
            let _confidence = optional_string(&args, "confidence")?;
            let msg = project::append_device_report(
                &proj_dir,
                &DeviceReportDraft {
                    device: device.to_string(),
                    driver,
                    game_version,
                    status: mapped_status.to_string(),
                    fps_avg,
                    notes,
                    ..Default::default()
                },
            )
            .map_err(|e| ToolError::Execution(e.to_string()))?;
            Ok(json!({
                "ok": true,
                "status": mapped_status,
                "device": device,
                "message": msg,
                "compatPath": proj_dir.join("compat.toml").display().to_string(),
            }))
        }
        "profile.show" => {
            let proj_dir = PathBuf::from(required_string(&args, "project_dir")?);
            let doc = profile_edit::load_runtime_profile(&proj_dir).map_err(|e| ToolError::Execution(e.to_string()))?;
            let game_tsv_path = proj_dir.join("profile").join("game.tsv");
            let game_tsv = if game_tsv_path.is_file() {
                core_read(&game_tsv_path).ok().and_then(|b| mncf::decode(&b).ok())
            } else {
                None
            };
            Ok(json!({
                "ok": true,
                "runtime": doc,
                "gameTsv": game_tsv,
            }))
        }
        "profile.set" => {
            let proj_dir = PathBuf::from(required_string(&args, "project_dir")?);
            let key = required_string(&args, "key")?;
            let value = required_string(&args, "value")?;
            let mut doc =
                profile_edit::load_runtime_profile(&proj_dir).map_err(|e| ToolError::Execution(e.to_string()))?;
            profile_edit::set_runtime_doc_key(&mut doc, key, value)
                .map_err(|e| ToolError::InvalidArguments(e.to_string()))?;
            let report =
                profile_edit::save_runtime_profile(&proj_dir, &doc).map_err(|e| ToolError::Execution(e.to_string()))?;
            serde_json::to_value(report).map_err(|e| ToolError::Execution(e.to_string()))
        }
        "patches.add_op" => {
            let proj_dir = PathBuf::from(required_string(&args, "project_dir")?);
            let op_name = required_string(&args, "name")?;
            let offset = required_string(&args, "offset")?;
            let bytes = required_string(&args, "bytes")?;
            let module = optional_string(&args, "module")?.unwrap_or("main");
            let expect = optional_string(&args, "expect")?;
            let id = optional_string(&args, "id")?;
            let dump_dir = optional_string(&args, "dump_dir")?.map(PathBuf::from);
            let report = profile_edit::append_patch_op(
                &proj_dir,
                op_name,
                offset,
                bytes,
                module,
                expect,
                id,
                dump_dir.as_deref(),
            )
            .map_err(|e| ToolError::Execution(e.to_string()))?;
            serde_json::to_value(report).map_err(|e| ToolError::Execution(e.to_string()))
        }
        "kit.fps_preview" => {
            let proj_dir = PathBuf::from(required_string(&args, "project_dir")?);
            let cfg_val = args
                .get("config")
                .cloned()
                .ok_or_else(|| ToolError::InvalidArguments("missing required object 'config'".into()))?;
            let cfg: kit_workflows::FpsConfigDoc = serde_json::from_value(cfg_val)
                .map_err(|e| ToolError::InvalidArguments(format!("invalid 'config': {e}")))?;
            let dump_dir = optional_string(&args, "dump_dir")?.map(PathBuf::from);
            let rep = kit_workflows::preview_fps_config(&proj_dir, &cfg, dump_dir.as_deref())
                .map_err(|e| ToolError::Execution(e.to_string()))?;
            serde_json::to_value(rep).map_err(|e| ToolError::Execution(e.to_string()))
        }
        "kit.fps_save" => {
            let proj_dir = PathBuf::from(required_string(&args, "project_dir")?);
            let cfg_val = args
                .get("config")
                .cloned()
                .ok_or_else(|| ToolError::InvalidArguments("missing required object 'config'".into()))?;
            let cfg: kit_workflows::FpsConfigDoc = serde_json::from_value(cfg_val)
                .map_err(|e| ToolError::InvalidArguments(format!("invalid 'config': {e}")))?;
            let dump_dir = optional_string(&args, "dump_dir")?.map(PathBuf::from);
            let rep = kit_workflows::save_fps_config(&proj_dir, &cfg, dump_dir.as_deref())
                .map_err(|e| ToolError::Execution(e.to_string()))?;
            serde_json::to_value(rep).map_err(|e| ToolError::Execution(e.to_string()))
        }
        "kit.options_preview" => {
            let proj_dir = PathBuf::from(required_string(&args, "project_dir")?);
            let cfg_val = args
                .get("config")
                .cloned()
                .ok_or_else(|| ToolError::InvalidArguments("missing required object 'config'".into()))?;
            let cfg: kit_workflows::OptionsWorkflowDoc = serde_json::from_value(cfg_val)
                .map_err(|e| ToolError::InvalidArguments(format!("invalid 'config': {e}")))?;
            let gpu = optional_string(&args, "gpu")?;
            let driver = optional_string(&args, "driver")?;
            let rep = kit_workflows::preview_options_workflow(&proj_dir, &cfg, gpu, driver)
                .map_err(|e| ToolError::Execution(e.to_string()))?;
            serde_json::to_value(rep).map_err(|e| ToolError::Execution(e.to_string()))
        }
        "kit.options_save" => {
            let proj_dir = PathBuf::from(required_string(&args, "project_dir")?);
            let cfg_val = args
                .get("config")
                .cloned()
                .ok_or_else(|| ToolError::InvalidArguments("missing required object 'config'".into()))?;
            let cfg: kit_workflows::OptionsWorkflowDoc = serde_json::from_value(cfg_val)
                .map_err(|e| ToolError::InvalidArguments(format!("invalid 'config': {e}")))?;
            let rep = kit_workflows::save_options_workflow(&proj_dir, &cfg)
                .map_err(|e| ToolError::Execution(e.to_string()))?;
            serde_json::to_value(rep).map_err(|e| ToolError::Execution(e.to_string()))
        }
        "kit.compat_features" => {
            let proj_dir = PathBuf::from(required_string(&args, "project_dir")?);
            let rep =
                kit_workflows::derive_compat_features(&proj_dir).map_err(|e| ToolError::Execution(e.to_string()))?;
            serde_json::to_value(rep).map_err(|e| ToolError::Execution(e.to_string()))
        }
        "display.edit_preview" => {
            let proj_dir = PathBuf::from(required_string(&args, "project_dir")?);
            let cfg_val = args
                .get("config")
                .cloned()
                .ok_or_else(|| ToolError::InvalidArguments("missing required object 'config'".into()))?;
            let cfg: kit_workflows::ScreenConfigDoc = serde_json::from_value(cfg_val)
                .map_err(|e| ToolError::InvalidArguments(format!("invalid 'config': {e}")))?;
            let aspect = optional_string(&args, "aspect")?;
            let mode = match optional_string(&args, "mode")? {
                Some(m) => OperationMode::parse(m).map_err(|e| ToolError::InvalidArguments(e.to_string()))?,
                None => OperationMode::Handheld,
            };
            let rep = kit_workflows::preview_screen_config(&proj_dir, &cfg, aspect, mode)
                .map_err(|e| ToolError::Execution(e.to_string()))?;
            serde_json::to_value(rep).map_err(|e| ToolError::Execution(e.to_string()))
        }
        "display.edit_save" => {
            let proj_dir = PathBuf::from(required_string(&args, "project_dir")?);
            let cfg_val = args
                .get("config")
                .cloned()
                .ok_or_else(|| ToolError::InvalidArguments("missing required object 'config'".into()))?;
            let cfg: kit_workflows::ScreenConfigDoc = serde_json::from_value(cfg_val)
                .map_err(|e| ToolError::InvalidArguments(format!("invalid 'config': {e}")))?;
            let aspect = optional_string(&args, "aspect")?;
            let mode = match optional_string(&args, "mode")? {
                Some(m) => OperationMode::parse(m).map_err(|e| ToolError::InvalidArguments(e.to_string()))?,
                None => OperationMode::Handheld,
            };
            let rep = kit_workflows::save_screen_config(&proj_dir, &cfg, aspect, mode)
                .map_err(|e| ToolError::Execution(e.to_string()))?;
            serde_json::to_value(rep).map_err(|e| ToolError::Execution(e.to_string()))
        }
        "display.aspect_patch_preview" => {
            let proj_dir = PathBuf::from(required_string(&args, "project_dir")?);
            let draft_val = args
                .get("draft")
                .cloned()
                .ok_or_else(|| ToolError::InvalidArguments("missing required object 'draft'".into()))?;
            let draft: kit_workflows::AspectPatchDraft = serde_json::from_value(draft_val)
                .map_err(|e| ToolError::InvalidArguments(format!("invalid 'draft': {e}")))?;
            let dump_dir = optional_string(&args, "dump_dir")?.map(PathBuf::from);
            let rep = kit_workflows::preview_aspect_patch(&proj_dir, &draft, dump_dir.as_deref())
                .map_err(|e| ToolError::Execution(e.to_string()))?;
            serde_json::to_value(rep).map_err(|e| ToolError::Execution(e.to_string()))
        }
        "display.aspect_patch_save" => {
            let proj_dir = PathBuf::from(required_string(&args, "project_dir")?);
            let draft_val = args
                .get("draft")
                .cloned()
                .ok_or_else(|| ToolError::InvalidArguments("missing required object 'draft'".into()))?;
            let draft: kit_workflows::AspectPatchDraft = serde_json::from_value(draft_val)
                .map_err(|e| ToolError::InvalidArguments(format!("invalid 'draft': {e}")))?;
            let dump_dir = optional_string(&args, "dump_dir")?.map(PathBuf::from);
            let rep = kit_workflows::save_aspect_patch(&proj_dir, &draft, dump_dir.as_deref())
                .map_err(|e| ToolError::Execution(e.to_string()))?;
            serde_json::to_value(rep).map_err(|e| ToolError::Execution(e.to_string()))
        }
        _ => Err(ToolError::UnknownTool(format!("unknown tool {name:?}"))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registry_excludes_signing_and_key_tools() {
        let tools = list_tools();
        let names: Vec<&str> = tools.iter().map(|t| t.name.as_str()).collect();
        assert_eq!(
            names,
            vec![
                "dump.inspect",
                "lab.targets",
                "lab.push_artifact",
                "lab.pull_seeds",
                "lab.run_smoke",
                "check.file",
                "kit.verify",
                "kit.export",
                "kit.diff",
                "targets.list",
                "project.init",
                "project.export",
                "artifact.verify",
                "display.plan",
                "content.list",
                "content.preview",
                "profile.check_patches",
                "recomp.engines",
                "recomp.connect_engine",
                "recomp.doctor",
                "recomp.build_importer",
                "recomp.probe",
                "recomp.ingest",
                "recomp.survey",
                "recomp.pack",
                "recomp.port_update",
                "recomp.diagnose",
                "recomp.next",
                "lab.pull_logs",
                "project.info",
                "project.validate",
                "project.compat_add_report",
                "profile.show",
                "profile.set",
                "patches.add_op",
                "kit.fps_preview",
                "kit.fps_save",
                "kit.options_preview",
                "kit.options_save",
                "kit.compat_features",
                "display.edit_preview",
                "display.edit_save",
                "display.aspect_patch_preview",
                "display.aspect_patch_save",
            ]
        );
        for name in &names {
            assert!(!is_forbidden_tool_name(name));
        }

        let ctx = AgentContext::with_lab(LabRegistry::new());
        assert!(matches!(call_tool(&ctx, "kit.sign", json!({})), Err(ToolError::Forbidden(_))));
        assert!(matches!(call_tool(&ctx, "keystore.export", json!({})), Err(ToolError::Forbidden(_))));
        assert!(matches!(call_tool(&ctx, "unknown.tool", json!({})), Err(ToolError::UnknownTool(_))));
    }

    #[test]
    fn lab_tools_dispatch_and_refuse_release_package() {
        use std::sync::Arc;
        use std::time::Duration;

        use mncf::signature::sha256_hex;

        use crate::lab::{AndroidAdbBackend, CommandOutput, CommandRunner, DesktopLocalBackend, DesktopTargetSpec};

        struct FakeAdb {
            art_sha: String,
            seed_sha: String,
            seed_bytes: Vec<u8>,
        }

        impl CommandRunner for FakeAdb {
            fn run(
                &self,
                _program: &Path,
                args: &[&str],
                _stdin: Option<&[u8]>,
                _timeout: Duration,
            ) -> std::result::Result<CommandOutput, String> {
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
                if joined.contains("exec-in") {
                    return Ok(CommandOutput { ok: true, stdout: Vec::new(), stderr: String::new() });
                }
                if joined.contains("sha256sum /data/local/tmp/mistel-stage-") {
                    return Ok(CommandOutput {
                        ok: true,
                        stdout: format!("{}  stage\n", self.art_sha).into_bytes(),
                        stderr: String::new(),
                    });
                }
                if joined.contains("files/incoming/test.mncf") {
                    return Ok(CommandOutput { ok: true, stdout: b"@@written\n".to_vec(), stderr: String::new() });
                }
                if joined.contains("rm -f /data/local/tmp/mistel-stage-") {
                    return Ok(CommandOutput { ok: true, stdout: Vec::new(), stderr: String::new() });
                }
                if joined.contains("ls -1") {
                    return Ok(CommandOutput {
                        ok: true,
                        stdout: format!("{}  files/seeds/0100000000ABC000/pre.seed\n", self.seed_sha).into_bytes(),
                        stderr: String::new(),
                    });
                }
                if joined.contains("cat files/seeds/0100000000ABC000/pre.seed") {
                    return Ok(CommandOutput { ok: true, stdout: self.seed_bytes.clone(), stderr: String::new() });
                }
                Err(format!("unexpected adb call: {joined}"))
            }
        }

        let dir = std::env::temp_dir().join(format!("mistel-agent-lab-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let mncf_path = dir.join("test.mncf");
        let mncf_bytes = b"format = \"mncf/1\"\nname = \"Agent Test\"\n[game]\nplatform = \"switch\"\nid = \"0100000000ABC000\"\n[[cheat]]\nid = \"c\"\nname = \"C\"\n[[cheat.write]]\nat = { region = \"heap\", offset = 0x0 }\ntype = \"u32\"\nvalue = 1\n";
        std::fs::write(&mncf_path, mncf_bytes).unwrap();
        let art_sha = sha256_hex(mncf_bytes);

        let seed_bytes = b"AGENT_SEED_V1".to_vec();
        let seed_sha = sha256_hex(&seed_bytes);

        let sandbox = dir.join("sandbox");
        std::fs::create_dir_all(&sandbox).unwrap();
        let exe = dir.join("pc.bin");
        std::fs::write(&exe, b"bin").unwrap();

        let mut reg = LabRegistry::new();
        reg.register(Box::new(AndroidAdbBackend::with_runner(
            Some(PathBuf::from("adb")),
            Arc::new(FakeAdb { art_sha: art_sha.clone(), seed_sha, seed_bytes: seed_bytes.clone() }),
        )));
        reg.register(Box::new(DesktopLocalBackend::new(vec![DesktopTargetSpec {
            id: "pc".to_string(),
            label: "PC".to_string(),
            executable: exe,
            save_sandbox_dir: sandbox.clone(),
            arch: "x86_64".to_string(),
            test_only: true,
        }])));
        let ctx = AgentContext::with_lab(reg);

        assert!(matches!(
            call_tool(
                &ctx,
                "lab.push_artifact",
                json!({
                    "target": "android-adb:SYNTH0001TEST:dev.nxnative.android.peanuts",
                    "artifact": mncf_path.to_string_lossy()
                })
            ),
            Err(ToolError::Execution(msg)) if msg.contains("release build")
        ));
        assert!(matches!(
            call_tool(
                &ctx,
                "lab.pull_seeds",
                json!({
                    "target": "dev.nxnative.android.peanuts",
                    "title_id": "0100000000ABC000",
                    "out_dir": dir.join("out").to_string_lossy()
                })
            ),
            Err(ToolError::Execution(msg)) if msg.contains("release build")
        ));

        let push_res = call_tool(
            &ctx,
            "lab.push_artifact",
            json!({
                "target": "android-adb:SYNTH0001TEST:dev.nxnative.android.test.peanuts",
                "artifact": mncf_path.to_string_lossy()
            }),
        )
        .unwrap();
        assert_eq!(push_res["pushed"], true);
        assert_eq!(push_res["sha256"], art_sha);

        let out_seeds = dir.join("out-seeds");
        let pull_res = call_tool(
            &ctx,
            "lab.pull_seeds",
            json!({
                "target": "android-adb:SYNTH0001TEST:dev.nxnative.android.test.peanuts",
                "title_id": "0100000000ABC000",
                "out_dir": out_seeds.to_string_lossy()
            }),
        )
        .unwrap();
        assert_eq!(pull_res["pulledCount"], 1);
        assert_eq!(std::fs::read(out_seeds.join("pre.seed")).unwrap(), seed_bytes);

        assert!(matches!(
            call_tool(
                &ctx,
                "lab.run_smoke",
                json!({
                    "target_id": "dev.nxnative.android.peanuts",
                    "title_id": "0100000000ABC000",
                    "dry_run": true
                })
            ),
            Err(ToolError::Execution(msg)) if msg.contains("release build")
        ));

        let smoke_res = call_tool(
            &ctx,
            "lab.run_smoke",
            json!({
                "target_id": "desktop-local:pc",
                "title_id": "0100000000ABC000",
                "aspects": ["16:9", "20:9"],
                "seconds": 5,
                "dry_run": true
            }),
        )
        .unwrap();
        assert_eq!(smoke_res["ok"], true);
        assert_eq!(smoke_res["dryRun"], true);
        assert_eq!(smoke_res["saveIsolated"], true);
        assert_eq!(smoke_res["runs"].as_array().unwrap().len(), 2);

        let logs_out = dir.join("pulled-logs");
        let desk_logs_dir = sandbox.join("logs");
        std::fs::create_dir_all(&desk_logs_dir).unwrap();
        std::fs::write(desk_logs_dir.join("game.log"), b"synthetic run log\n").unwrap();
        let pull_logs = call_tool(
            &ctx,
            "lab.pull_logs",
            json!({
                "target_id": "desktop-local:pc",
                "out_dir": logs_out.to_string_lossy()
            }),
        )
        .unwrap();
        assert_eq!(pull_logs["ok"], true);
        assert!(logs_out.join("game.log").is_file());

        let blank_proj = dir.join("agent-proj");
        let init_res = call_tool(
            &ctx,
            "project.init",
            json!({
                "blank": true,
                "output_dir": blank_proj.to_string_lossy(),
                "title_id": "0100000000ABC000",
                "name": "Agent Blank Project"
            }),
        )
        .unwrap();
        assert_eq!(init_res["ok"], true);

        let pinfo = call_tool(&ctx, "project.info", json!({ "project_dir": blank_proj.to_string_lossy() })).unwrap();
        assert_eq!(pinfo["titleId"], "0100000000ABC000");

        let pval = call_tool(&ctx, "project.validate", json!({ "project_dir": blank_proj.to_string_lossy() })).unwrap();
        assert_eq!(pval["ok"], true);

        let pset = call_tool(
            &ctx,
            "profile.set",
            json!({ "project_dir": blank_proj.to_string_lossy(), "key": "memory.mem_mode", "value": "large_pool" }),
        )
        .unwrap();
        assert_eq!(pset["ok"], true);

        let pshow = call_tool(&ctx, "profile.show", json!({ "project_dir": blank_proj.to_string_lossy() })).unwrap();
        assert_eq!(pshow["runtime"]["memMode"], "large_pool");

        let add_op = call_tool(
            &ctx,
            "patches.add_op",
            json!({
                "project_dir": blank_proj.to_string_lossy(),
                "name": "nop",
                "id": "skip-wait",
                "offset": "0x1000",
                "expect": "1F 20 03 D5",
                "bytes": "1F2003D5"
            }),
        )
        .unwrap();
        assert_eq!(add_op["valid"], true);

        let compat = call_tool(
            &ctx,
            "project.compat_add_report",
            json!({
                "project_dir": blank_proj.to_string_lossy(),
                "status": "working",
                "device": "Test Handheld"
            }),
        )
        .unwrap();
        assert_eq!(compat["ok"], true);

        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn resolve_agent_config_dir_prefers_desktop_id_and_respects_override() {
        let dir = std::env::temp_dir().join(format!("mistel-agent-cfg-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let base = dir.join("appdata");
        std::fs::create_dir_all(&base).unwrap();

        let explicit = dir.join("custom");
        assert_eq!(
            resolve_agent_config_dir_with(Some(explicit.as_os_str()), Some(base.as_os_str()), None, None),
            explicit
        );
        assert_eq!(
            resolve_agent_config_dir_with(None, Some(base.as_os_str()), None, None),
            base.join(DESKTOP_APP_CONFIG_ID)
        );

        let legacy_dir = base.join("mistel");
        std::fs::create_dir_all(&legacy_dir).unwrap();
        std::fs::write(legacy_dir.join("recomp-env.toml"), "active_engine = \"peanuts\"\n").unwrap();
        assert_eq!(resolve_agent_config_dir_with(None, Some(base.as_os_str()), None, None), legacy_dir);

        let desktop_dir = base.join(DESKTOP_APP_CONFIG_ID);
        std::fs::create_dir_all(&desktop_dir).unwrap();
        std::fs::write(desktop_dir.join("recomp-env.toml"), "active_engine = \"peanuts\"\n").unwrap();
        assert_eq!(resolve_agent_config_dir_with(None, Some(base.as_os_str()), None, None), desktop_dir);

        std::fs::remove_dir_all(&dir).unwrap();
    }
}
