//! Recompilation workbench and managed toolchain commands (`recomp`, `engines`, `toolchain`).

use std::path::PathBuf;
use std::process::ExitCode;

use mistel_core::agent::{call_tool, AgentContext};
use mistel_core::recomp::{
    ConnectEngineOptions, ConnectEngineReport, EngineDescriptor, RecompBuildImporterReport,
    RecompDiagnoseReport, RecompDoctorReport, RecompGuideReport, RecompIngestReport,
    RecompPackReport, RecompPortUpdateReport, RecompProbeReport, RecompSurveyReport,
};
use serde_json::{json, Value};

use crate::cli::{
    exit_code, resolve_app_paths, ArgSpec, CommandSpec, FlagSpec, Group, Locality, EXIT_FAIL,
    EXIT_OK, EXIT_USAGE,
};
use crate::output::{
    print_blocks, print_error, print_json_value, Block, Cell, Column, OutputContext, OutputFormat,
    Tone,
};

const ENV_FLAGS: &[FlagSpec] = &[
    FlagSpec::option(
        "repo",
        None,
        "dir",
        "Path to Peanuts Native repository checkout",
    ),
    FlagSpec::option("keys", None, "file", "Path to local prod.keys file"),
    FlagSpec::option(
        "firmware",
        None,
        "path",
        "Path to local Switch firmware folder",
    ),
    FlagSpec::option("python", None, "bin", "Python 3 executable override"),
    FlagSpec::option("importer", None, "bin", "nximport_cli executable override"),
];

const ENGINE_ARGS: &[ArgSpec] = &[ArgSpec::optional(
    "engine_id",
    "Engine identifier (defaults to peanuts)",
)];

const PROBE_ARGS: &[ArgSpec] = &[ArgSpec::variadic_required(
    "input",
    "One or more .nsp, .xci, .nsz, .xcz, or .nup files",
)];

const INGEST_ARGS: &[ArgSpec] = &[ArgSpec::variadic_required(
    "input",
    "One or more .nsp, .xci, .nsz, .xcz, or .nup files",
)];

const SURVEY_ARGS: &[ArgSpec] = &[ArgSpec::required(
    "work-or-exefs-dir",
    "Work directory or ExeFS directory to inspect",
)];

const PACK_ARGS: &[ArgSpec] = &[ArgSpec::variadic_required(
    "input",
    "One or more .nsp, .xci, .nsz, .xcz, or .nup inputs",
)];

const DIAGNOSE_ARGS: &[ArgSpec] = &[ArgSpec::required("log", "Path to Peanuts run log file")];

const NEXT_ARGS: &[ArgSpec] = &[ArgSpec::optional(
    "project-dir",
    "Optional Mistel project directory",
)];

const ENGINES_FLAGS: &[FlagSpec] = ENV_FLAGS;

const CONNECT_ENGINE_FLAGS: &[FlagSpec] = &[
    FlagSpec::option(
        "local",
        None,
        "dir",
        "Link an existing local engine checkout",
    ),
    FlagSpec::option("url", None, "url", "Git repository URL to clone"),
    FlagSpec::option("branch", None, "branch", "Git branch to checkout"),
    FlagSpec::option(
        "dir",
        None,
        "target",
        "Destination directory for cloned engine",
    ),
    FlagSpec::flag(
        "no-activate",
        "Do not set this engine active in recomp-env.toml",
    ),
    FlagSpec::flag("dry-run", "Preview clone/link plan without modifying disk"),
];

const BUILD_IMPORTER_FLAGS: &[FlagSpec] = &[
    FlagSpec::option("build-dir", None, "dir", "CMake build directory override"),
    FlagSpec::flag("dry-run", "Preview CMake build commands without executing"),
    FlagSpec::option(
        "repo",
        None,
        "dir",
        "Path to Peanuts Native repository checkout",
    ),
    FlagSpec::option("keys", None, "file", "Path to local prod.keys file"),
    FlagSpec::option(
        "firmware",
        None,
        "path",
        "Path to local Switch firmware folder",
    ),
    FlagSpec::option("python", None, "bin", "Python 3 executable override"),
    FlagSpec::option("importer", None, "bin", "nximport_cli executable override"),
];

const INGEST_FLAGS: &[FlagSpec] = &[
    FlagSpec::option(
        "out",
        Some('o'),
        "work-dir",
        "Destination work directory (required)",
    ),
    FlagSpec::option("title", None, "tid", "Base 16-hex Title ID filter"),
    FlagSpec::flag("fonts", "Also extract Switch firmware shared fonts"),
    FlagSpec::flag("dry-run", "Preview ingest plan without writing files"),
    FlagSpec::option(
        "repo",
        None,
        "dir",
        "Path to Peanuts Native repository checkout",
    ),
    FlagSpec::option("keys", None, "file", "Path to local prod.keys file"),
    FlagSpec::option(
        "firmware",
        None,
        "path",
        "Path to local Switch firmware folder",
    ),
    FlagSpec::option("python", None, "bin", "Python 3 executable override"),
    FlagSpec::option("importer", None, "bin", "nximport_cli executable override"),
];

const SURVEY_FLAGS: &[FlagSpec] = &[
    FlagSpec::option(
        "ref",
        None,
        "exefs-dir",
        "Reference ExeFS directory for diffing",
    ),
    FlagSpec::flag(
        "dry-run",
        "Preview survey commands without running Python helpers",
    ),
    FlagSpec::option(
        "repo",
        None,
        "dir",
        "Path to Peanuts Native repository checkout",
    ),
    FlagSpec::option("keys", None, "file", "Path to local prod.keys file"),
    FlagSpec::option(
        "firmware",
        None,
        "path",
        "Path to local Switch firmware folder",
    ),
    FlagSpec::option("python", None, "bin", "Python 3 executable override"),
    FlagSpec::option("importer", None, "bin", "nximport_cli executable override"),
];

const PACK_FLAGS: &[FlagSpec] = &[
    FlagSpec::option("nup", None, "file", "Output .nup container path"),
    FlagSpec::option("update", None, "u32", "Update version integer filter"),
    FlagSpec::flag(
        "any-version",
        "Allow packing regardless of registered kit version",
    ),
    FlagSpec::flag(
        "code-only",
        "Only run code rewriter without full shader translation",
    ),
    FlagSpec::flag("dry-run", "Preview pack commands without running"),
    FlagSpec::option(
        "repo",
        None,
        "dir",
        "Path to Peanuts Native repository checkout",
    ),
    FlagSpec::option("keys", None, "file", "Path to local prod.keys file"),
    FlagSpec::option(
        "firmware",
        None,
        "path",
        "Path to local Switch firmware folder",
    ),
    FlagSpec::option("python", None, "bin", "Python 3 executable override"),
    FlagSpec::option("importer", None, "bin", "nximport_cli executable override"),
];

const PORT_UPDATE_FLAGS: &[FlagSpec] = &[
    FlagSpec::option(
        "old",
        None,
        "exefs-dir",
        "Previous ExeFS directory (required)",
    ),
    FlagSpec::option(
        "new",
        None,
        "exefs-dir",
        "Updated ExeFS directory (required)",
    ),
    FlagSpec::option(
        "project",
        None,
        "dir",
        "Mistel project directory (required)",
    ),
    FlagSpec::option(
        "version",
        None,
        "ver",
        "Display version label for the new build",
    ),
    FlagSpec::flag(
        "dry-run",
        "Preview ported patch sites without modifying project",
    ),
    FlagSpec::option(
        "repo",
        None,
        "dir",
        "Path to Peanuts Native repository checkout",
    ),
    FlagSpec::option("keys", None, "file", "Path to local prod.keys file"),
    FlagSpec::option(
        "firmware",
        None,
        "path",
        "Path to local Switch firmware folder",
    ),
    FlagSpec::option("python", None, "bin", "Python 3 executable override"),
    FlagSpec::option("importer", None, "bin", "nximport_cli executable override"),
];

const DIAGNOSE_FLAGS: &[FlagSpec] = &[
    FlagSpec::option(
        "logcat",
        None,
        "file",
        "Optional Android logcat capture file",
    ),
    FlagSpec::option("exit", None, "file", "Optional exit info file"),
    FlagSpec::option_default(
        "tail",
        None,
        "N",
        "20",
        "Number of trailing log lines to inspect",
    ),
    FlagSpec::option(
        "repo",
        None,
        "dir",
        "Path to Peanuts Native repository checkout",
    ),
    FlagSpec::option("keys", None, "file", "Path to local prod.keys file"),
    FlagSpec::option(
        "firmware",
        None,
        "path",
        "Path to local Switch firmware folder",
    ),
    FlagSpec::option("python", None, "bin", "Python 3 executable override"),
    FlagSpec::option("importer", None, "bin", "nximport_cli executable override"),
];

const NEXT_FLAGS: &[FlagSpec] = &[
    FlagSpec::option("work", None, "dir", "Work directory from recomp ingest"),
    FlagSpec::option(
        "repo",
        None,
        "dir",
        "Path to Peanuts Native repository checkout",
    ),
    FlagSpec::option("keys", None, "file", "Path to local prod.keys file"),
    FlagSpec::option(
        "firmware",
        None,
        "path",
        "Path to local Switch firmware folder",
    ),
    FlagSpec::option("python", None, "bin", "Python 3 executable override"),
    FlagSpec::option("importer", None, "bin", "nximport_cli executable override"),
];

const ALIAS_ENGINES_LIST: &[&str] = &["engines", "list"];
const ALIAS_ENGINES_CONNECT: &[&str] = &["engines", "connect"];

const TOOLCHAIN_INSTALL_FLAGS: &[FlagSpec] = &[
    FlagSpec::option(
        "engine",
        None,
        "id",
        "Target recompilation engine id (defaults to active or peanuts)",
    ),
    FlagSpec::flag(
        "dry-run",
        "Inspect toolchain state and planned install stages without downloading",
    ),
];

pub fn specs() -> Vec<CommandSpec> {
    vec![
        CommandSpec {
            path: &["recomp", "engines"],
            aliases: &[ALIAS_ENGINES_LIST],
            group: Group::Recomp,
            summary: "List supported and custom recompilation engines.",
            description: "Lists catalog target engines, local checkout paths, and active selection.",
            locality: Locality::Offline,
            args: &[],
            flags: ENGINES_FLAGS,
            examples: &["mistel-cli recomp engines", "mistel-cli engines list --json"],
        },
        CommandSpec {
            path: &["recomp", "connect-engine"],
            aliases: &[ALIAS_ENGINES_CONNECT],
            group: Group::Recomp,
            summary: "Connect or clone a target engine repository.",
            description: "Links a local engine directory or clones an official engine repository into Mistel's managed engines folder.",
            locality: Locality::Network,
            args: ENGINE_ARGS,
            flags: CONNECT_ENGINE_FLAGS,
            examples: &[
                "mistel-cli recomp connect-engine peanuts --dry-run",
                "mistel-cli recomp connect-engine peanuts --local /path/to/peanuts-native",
            ],
        },
        CommandSpec {
            path: &["recomp", "doctor"],
            aliases: &[],
            group: Group::Recomp,
            summary: "Check local recompilation dependencies and readiness.",
            description: "Verifies local Python, CMake, compiler, nximport_cli, engine checkout, and keys configuration.",
            locality: Locality::LocalTool,
            args: &[],
            flags: ENV_FLAGS,
            examples: &["mistel-cli recomp doctor", "mistel-cli recomp doctor --json"],
        },
        CommandSpec {
            path: &["recomp", "build-importer"],
            aliases: &[],
            group: Group::Recomp,
            summary: "Build nximport_cli from the connected engine source.",
            description: "Configures and builds the native nximport_cli container tool using CMake.",
            locality: Locality::LocalTool,
            args: &[],
            flags: BUILD_IMPORTER_FLAGS,
            examples: &["mistel-cli recomp build-importer --dry-run"],
        },
        CommandSpec {
            path: &["recomp", "probe"],
            aliases: &[],
            group: Group::Recomp,
            summary: "Probe local Switch containers (.nsp/.xci/.nup).",
            description: "Inspects game title IDs, base/update/DLC grouping, and versions via nximport_cli.",
            locality: Locality::LocalTool,
            args: PROBE_ARGS,
            flags: ENV_FLAGS,
            examples: &["mistel-cli recomp probe ./base.nsp ./upd.nsp"],
        },
        CommandSpec {
            path: &["recomp", "ingest"],
            aliases: &[],
            group: Group::Recomp,
            summary: "Ingest Switch containers into a local work directory.",
            description: "Packs .nup and extracts ExeFS modules (and optional firmware fonts) into a local work folder.",
            locality: Locality::LocalTool,
            args: INGEST_ARGS,
            flags: INGEST_FLAGS,
            examples: &["mistel-cli recomp ingest ./game.nsp -o ./work --dry-run"],
        },
        CommandSpec {
            path: &["recomp", "survey"],
            aliases: &[],
            group: Group::Recomp,
            summary: "Survey ExeFS modules for patches and loader needs.",
            description: "Runs insn_census, nso_syms, and loader_census helpers to produce a structured porting checklist.",
            locality: Locality::LocalTool,
            args: SURVEY_ARGS,
            flags: SURVEY_FLAGS,
            examples: &["mistel-cli recomp survey ./work --dry-run"],
        },
        CommandSpec {
            path: &["recomp", "pack"],
            aliases: &[],
            group: Group::Recomp,
            summary: "Run peanuts_build.py to rewrite code and build pack.",
            description: "Invokes the connected engine packer on local inputs and reports output status and errors.",
            locality: Locality::LocalTool,
            args: PACK_ARGS,
            flags: PACK_FLAGS,
            examples: &["mistel-cli recomp pack ./game.nsp --dry-run"],
        },
        CommandSpec {
            path: &["recomp", "port-update"],
            aliases: &[],
            group: Group::Recomp,
            summary: "Port fixed-offset patches across two ExeFS builds.",
            description: "Maps patch sites from an older ExeFS main NSO to a newer build and prints a build TOML snippet.",
            locality: Locality::LocalTool,
            args: &[],
            flags: PORT_UPDATE_FLAGS,
            examples: &[
                "mistel-cli recomp port-update --old ./old/exefs --new ./new/exefs --project ./kit --version 1.0.4 --dry-run",
            ],
        },
        CommandSpec {
            path: &["recomp", "diagnose"],
            aliases: &[],
            group: Group::Recomp,
            summary: "Diagnose a game run log with log_digest.py.",
            description: "Summarizes run stage, failure verdict, symptoms, and recommended next actions from run logs.",
            locality: Locality::LocalTool,
            args: DIAGNOSE_ARGS,
            flags: DIAGNOSE_FLAGS,
            examples: &["mistel-cli recomp diagnose ./run.log --tail 40"],
        },
        CommandSpec {
            path: &["recomp", "next"],
            aliases: &[],
            group: Group::Recomp,
            summary: "Show the 7-stage recompilation progress guide.",
            description: "Evaluates disk state across project and work directories to recommend the next command.",
            locality: Locality::Offline,
            args: NEXT_ARGS,
            flags: NEXT_FLAGS,
            examples: &["mistel-cli recomp next ./kit --work ./work"],
        },
        CommandSpec {
            path: &["toolchain", "status"],
            aliases: &[],
            group: Group::Recomp,
            summary: "Inspect managed toolchain and local build tool status.",
            description: "Checks micromamba, managed environment, git, python, cmake, gcc, importer, engine, and keys.",
            locality: Locality::Offline,
            args: &[],
            flags: &[],
            examples: &["mistel-cli toolchain status", "mistel-cli toolchain status --json"],
        },
        CommandSpec {
            path: &["toolchain", "install"],
            aliases: &[],
            group: Group::Recomp,
            summary: "Install or repair the managed zero-install toolchain and engine checkout.",
            description: "Downloads micromamba, creates the isolated conda-forge env, builds static zlib + nximport_cli, and connects the active engine.",
            locality: Locality::Network,
            args: &[],
            flags: TOOLCHAIN_INSTALL_FLAGS,
            examples: &["mistel-cli toolchain install --dry-run", "mistel-cli toolchain install"],
        },
    ]
}

pub fn dispatch(
    path: &[&str],
    args: &[&str],
    ctx: &AgentContext,
    out: &OutputContext,
) -> Option<ExitCode> {
    match path {
        ["recomp", "engines"] | ["engines", "list"] => Some(cmd_engines(args, ctx, out)),
        ["recomp", "connect-engine"] | ["engines", "connect"] => {
            Some(cmd_connect_engine(args, ctx, out))
        }
        ["recomp", "doctor"] => Some(cmd_doctor(args, ctx, out)),
        ["recomp", "build-importer"] => Some(cmd_build_importer(args, ctx, out)),
        ["recomp", "probe"] => Some(cmd_probe(args, ctx, out)),
        ["recomp", "ingest"] => Some(cmd_ingest(args, ctx, out)),
        ["recomp", "survey"] => Some(cmd_survey(args, ctx, out)),
        ["recomp", "pack"] => Some(cmd_pack(args, ctx, out)),
        ["recomp", "port-update"] => Some(cmd_port_update(args, ctx, out)),
        ["recomp", "diagnose"] => Some(cmd_diagnose(args, ctx, out)),
        ["recomp", "next"] => Some(cmd_next(args, ctx, out)),
        ["toolchain", "status"] => Some(cmd_toolchain_status(args, out)),
        ["toolchain", "install"] => Some(cmd_toolchain_install(args, out)),
        _ => None,
    }
}

fn effective_out(out: &OutputContext, local_json: bool) -> OutputContext {
    let mut eff = *out;
    if local_json && !eff.is_machine() {
        eff.format = OutputFormat::Json;
    }
    eff
}

fn apply_recomp_env_flag(
    rest: &[&str],
    idx: &mut usize,
    params: &mut serde_json::Map<String, Value>,
    cmd: &str,
    out: &OutputContext,
) -> Option<bool> {
    let arg = rest[*idx];
    let key = match arg {
        "--repo" => "peanuts_repo",
        "--keys" => "prod_keys",
        "--firmware" => "firmware",
        "--python" => "python",
        "--importer" => "nximport_cli",
        _ => return None,
    };
    if *idx + 1 >= rest.len() {
        print_error(
            &format!("recomp {cmd}"),
            &format!("{arg} requires a value"),
            None,
            out,
        );
        return Some(false);
    }
    params.insert(key.to_string(), json!(rest[*idx + 1]));
    *idx += 2;
    Some(true)
}

fn opt_cell(val: Option<&str>) -> Cell {
    match val {
        Some(v) if !v.trim().is_empty() => Cell::plain(v),
        _ => Cell::muted("-"),
    }
}

fn cmd_engines(args: &[&str], ctx: &AgentContext, out: &OutputContext) -> ExitCode {
    let mut params = serde_json::Map::new();
    let mut local_json = false;
    let mut i = 0;
    while i < args.len() {
        let arg = args[i];
        if arg == "--json" {
            local_json = true;
            i += 1;
        } else if let Some(ok) = apply_recomp_env_flag(args, &mut i, &mut params, "engines", out) {
            if !ok {
                return exit_code(EXIT_USAGE);
            }
        } else {
            print_error(
                "recomp engines",
                &format!("unexpected argument {arg:?}"),
                None,
                &effective_out(out, local_json),
            );
            return exit_code(EXIT_USAGE);
        }
    }
    let eff = effective_out(out, local_json);
    match call_tool(ctx, "recomp.engines", Value::Object(params)) {
        Ok(val) => {
            if eff.is_machine() {
                print_json_value(&val, &eff);
            } else if let Ok(list) = serde_json::from_value::<Vec<EngineDescriptor>>(val) {
                let connected_count = list.iter().filter(|e| e.connected).count();
                let rows: Vec<Vec<Cell>> = list
                    .iter()
                    .map(|e| {
                        let state_cell = if e.active && e.connected {
                            Cell::ok("active+connected")
                        } else if e.connected {
                            Cell::ok("connected")
                        } else if e.active {
                            Cell::info("active")
                        } else {
                            Cell::muted(&e.status)
                        };
                        vec![
                            Cell::accent(&e.id),
                            Cell::plain(&e.name),
                            Cell::plain(&e.format),
                            state_cell,
                            opt_cell(e.local_path.as_deref()),
                        ]
                    })
                    .collect();
                let mut blocks = vec![
                    Block::header_with_badge(
                        "Recompilation Engines",
                        Some(format!("{} engine(s) in catalog", list.len())),
                        format!("{connected_count} CONNECTED"),
                        if connected_count > 0 {
                            Tone::Ok
                        } else {
                            Tone::Warn
                        },
                    ),
                    Block::Table {
                        columns: vec![
                            Column::new("ID").min_width(8).priority(0),
                            Column::new("Name").min_width(12).priority(1),
                            Column::new("Format").min_width(6).priority(2),
                            Column::new("State").min_width(10).priority(0),
                            Column::new("Local Path").min_width(12).priority(2),
                        ],
                        rows,
                        empty_message: Some("No engines registered.".to_string()),
                    },
                ];
                if connected_count == 0 {
                    blocks.push(Block::hint(
                        "Run `mistel-cli recomp connect-engine peanuts` to clone or link an engine.",
                    ));
                }
                print_blocks(&blocks, &eff);
            }
            exit_code(EXIT_OK)
        }
        Err(e) => {
            print_error("recomp engines", &e.to_string(), None, &eff);
            exit_code(EXIT_FAIL)
        }
    }
}

fn cmd_connect_engine(args: &[&str], ctx: &AgentContext, out: &OutputContext) -> ExitCode {
    let mut engine_id: Option<&str> = None;
    let mut local_path: Option<&str> = None;
    let mut repo_url: Option<&str> = None;
    let mut branch: Option<&str> = None;
    let mut target_dir: Option<&str> = None;
    let mut set_active = true;
    let mut dry_run = false;
    let mut local_json = false;
    let mut i = 0;

    while i < args.len() {
        let arg = args[i];
        if arg == "--json" {
            local_json = true;
            i += 1;
        } else if arg == "--dry-run" {
            dry_run = true;
            i += 1;
        } else if arg == "--no-activate" {
            set_active = false;
            i += 1;
        } else if arg == "--local" {
            if i + 1 >= args.len() {
                print_error(
                    "recomp connect-engine",
                    "--local requires <dir>",
                    None,
                    &effective_out(out, local_json),
                );
                return exit_code(EXIT_USAGE);
            }
            local_path = Some(args[i + 1]);
            i += 2;
        } else if arg == "--url" {
            if i + 1 >= args.len() {
                print_error(
                    "recomp connect-engine",
                    "--url requires <url>",
                    None,
                    &effective_out(out, local_json),
                );
                return exit_code(EXIT_USAGE);
            }
            repo_url = Some(args[i + 1]);
            i += 2;
        } else if arg == "--branch" {
            if i + 1 >= args.len() {
                print_error(
                    "recomp connect-engine",
                    "--branch requires <branch>",
                    None,
                    &effective_out(out, local_json),
                );
                return exit_code(EXIT_USAGE);
            }
            branch = Some(args[i + 1]);
            i += 2;
        } else if arg == "--dir" {
            if i + 1 >= args.len() {
                print_error(
                    "recomp connect-engine",
                    "--dir requires <target>",
                    None,
                    &effective_out(out, local_json),
                );
                return exit_code(EXIT_USAGE);
            }
            target_dir = Some(args[i + 1]);
            i += 2;
        } else if arg.starts_with('-') || engine_id.is_some() {
            print_error(
                "recomp connect-engine",
                &format!("unexpected argument {arg:?}"),
                None,
                &effective_out(out, local_json),
            );
            return exit_code(EXIT_USAGE);
        } else {
            engine_id = Some(arg);
            i += 1;
        }
    }

    let eff = effective_out(out, local_json);
    let opts = ConnectEngineOptions {
        engine_id: engine_id.unwrap_or("peanuts").to_string(),
        local_path: local_path.map(PathBuf::from),
        repo_url: repo_url.map(str::to_string),
        branch: branch.map(str::to_string),
        target_dir: target_dir.map(PathBuf::from),
        set_active,
        dry_run,
    };
    let args_val = serde_json::to_value(&opts).unwrap_or(Value::Null);
    let mut mcp_args = serde_json::Map::new();
    if let Value::Object(map) = args_val {
        for (k, v) in map {
            if !v.is_null() {
                let snake = match k.as_str() {
                    "engineId" => "engine_id",
                    "localPath" => "local_path",
                    "repoUrl" => "repo_url",
                    "targetDir" => "target_dir",
                    "setActive" => "set_active",
                    "dryRun" => "dry_run",
                    other => other,
                };
                mcp_args.insert(snake.to_string(), v);
            }
        }
    }

    match call_tool(ctx, "recomp.connect_engine", Value::Object(mcp_args)) {
        Ok(val) => {
            if eff.is_machine() {
                print_json_value(&val, &eff);
            } else if let Ok(rep) = serde_json::from_value::<ConnectEngineReport>(val) {
                let (badge, tone) = if rep.dry_run {
                    ("DRY RUN", Tone::Info)
                } else if rep.ok {
                    ("CONNECTED", Tone::Ok)
                } else {
                    ("FAILED", Tone::Err)
                };
                let mut fields = vec![
                    ("Engine".to_string(), Cell::accent(&rep.engine_id)),
                    ("Action".to_string(), Cell::plain(&rep.action)),
                    (
                        "Active".to_string(),
                        if rep.active {
                            Cell::ok("yes")
                        } else {
                            Cell::muted("no")
                        },
                    ),
                    (
                        "Dry Run".to_string(),
                        Cell::plain(if rep.dry_run { "yes" } else { "no" }),
                    ),
                    ("Repo Path".to_string(), Cell::plain(&rep.repo_path)),
                ];
                if let Some(url) = &rep.repo_url {
                    fields.push(("Repo URL".to_string(), Cell::plain(url)));
                }
                if let Some(br) = &rep.branch {
                    fields.push(("Branch".to_string(), Cell::plain(br)));
                }
                let mut blocks = vec![
                    Block::header_with_badge(
                        "Engine Connection",
                        Some(rep.engine_id.clone()),
                        badge,
                        tone,
                    ),
                    Block::Fields(fields),
                ];
                if !rep.planned_commands.is_empty() {
                    blocks.push(Block::List {
                        title: Some("Planned Commands".to_string()),
                        items: rep
                            .planned_commands
                            .iter()
                            .map(|s| Cell::plain(s.as_str()))
                            .collect(),
                    });
                }
                if !rep.log_tail.is_empty() {
                    blocks.push(Block::List {
                        title: Some("Log Tail".to_string()),
                        items: rep
                            .log_tail
                            .iter()
                            .map(|s| Cell::muted(s.as_str()))
                            .collect(),
                    });
                }
                print_blocks(&blocks, &eff);
            }
            exit_code(EXIT_OK)
        }
        Err(e) => {
            print_error("recomp connect-engine", &e.to_string(), None, &eff);
            exit_code(EXIT_FAIL)
        }
    }
}

fn cmd_doctor(args: &[&str], ctx: &AgentContext, out: &OutputContext) -> ExitCode {
    let mut params = serde_json::Map::new();
    let mut local_json = false;
    let mut i = 0;
    while i < args.len() {
        let arg = args[i];
        if arg == "--json" {
            local_json = true;
            i += 1;
        } else if let Some(ok) = apply_recomp_env_flag(args, &mut i, &mut params, "doctor", out) {
            if !ok {
                return exit_code(EXIT_USAGE);
            }
        } else {
            print_error(
                "recomp doctor",
                &format!("unexpected argument {arg:?}"),
                None,
                &effective_out(out, local_json),
            );
            return exit_code(EXIT_USAGE);
        }
    }
    let eff = effective_out(out, local_json);
    match call_tool(ctx, "recomp.doctor", Value::Object(params)) {
        Ok(val) => {
            if eff.is_machine() {
                print_json_value(&val, &eff);
            } else if let Ok(rep) = serde_json::from_value::<RecompDoctorReport>(val) {
                let all_ready = rep.ready_for_ingest && rep.ready_for_survey && rep.ready_for_pack;
                let (badge, tone) = if all_ready {
                    ("READY", Tone::Ok)
                } else {
                    ("INCOMPLETE", Tone::Warn)
                };
                let yes_no = |b: bool| {
                    if b {
                        Cell::ok("yes")
                    } else {
                        Cell::warn("no")
                    }
                };
                let rows: Vec<Vec<Cell>> = rep
                    .items
                    .iter()
                    .map(|item| {
                        let st = if item.ok {
                            Cell::ok("ok")
                        } else if item.required {
                            Cell::err("missing")
                        } else {
                            Cell::warn("missing")
                        };
                        vec![
                            Cell::accent(&item.id),
                            st,
                            Cell::plain(if item.required { "yes" } else { "no" }),
                            opt_cell(item.resolved_path.as_deref()),
                            Cell::plain(&item.detail),
                        ]
                    })
                    .collect();
                let mut blocks = vec![
                    Block::header_with_badge("Recomp Doctor", None, badge, tone),
                    Block::Fields(vec![
                        ("Ingest Ready".to_string(), yes_no(rep.ready_for_ingest)),
                        ("Survey Ready".to_string(), yes_no(rep.ready_for_survey)),
                        ("Pack Ready".to_string(), yes_no(rep.ready_for_pack)),
                        ("Diagnose Ready".to_string(), yes_no(rep.ready_for_diagnose)),
                        (
                            "Title Keys Beside".to_string(),
                            if rep.has_title_keys_beside {
                                Cell::ok("yes")
                            } else {
                                Cell::muted("no")
                            },
                        ),
                    ]),
                    Block::Section {
                        title: "Dependencies".to_string(),
                    },
                    Block::Table {
                        columns: vec![
                            Column::new("Check").min_width(10).priority(0),
                            Column::new("Status").min_width(7).priority(0),
                            Column::new("Required").min_width(8).priority(2),
                            Column::new("Path").min_width(10).priority(2),
                            Column::new("Detail").min_width(12).priority(1),
                        ],
                        rows,
                        empty_message: Some("No checks reported.".to_string()),
                    },
                ];
                if !rep.warnings.is_empty() {
                    blocks.push(Block::List {
                        title: Some("Warnings".to_string()),
                        items: rep
                            .warnings
                            .iter()
                            .map(|s| Cell::warn(s.as_str()))
                            .collect(),
                    });
                }
                print_blocks(&blocks, &eff);
            }
            exit_code(EXIT_OK)
        }
        Err(e) => {
            print_error("recomp doctor", &e.to_string(), None, &eff);
            exit_code(EXIT_FAIL)
        }
    }
}

fn cmd_build_importer(args: &[&str], ctx: &AgentContext, out: &OutputContext) -> ExitCode {
    let mut params = serde_json::Map::new();
    let mut local_json = false;
    let mut i = 0;
    while i < args.len() {
        let arg = args[i];
        if arg == "--json" {
            local_json = true;
            i += 1;
        } else if arg == "--dry-run" {
            params.insert("dry_run".into(), json!(true));
            i += 1;
        } else if arg == "--build-dir" {
            if i + 1 >= args.len() {
                print_error(
                    "recomp build-importer",
                    "--build-dir requires <dir>",
                    None,
                    &effective_out(out, local_json),
                );
                return exit_code(EXIT_USAGE);
            }
            params.insert("build_dir".into(), json!(args[i + 1]));
            i += 2;
        } else if let Some(ok) =
            apply_recomp_env_flag(args, &mut i, &mut params, "build-importer", out)
        {
            if !ok {
                return exit_code(EXIT_USAGE);
            }
        } else {
            print_error(
                "recomp build-importer",
                &format!("unexpected argument {arg:?}"),
                None,
                &effective_out(out, local_json),
            );
            return exit_code(EXIT_USAGE);
        }
    }
    let eff = effective_out(out, local_json);
    match call_tool(ctx, "recomp.build_importer", Value::Object(params)) {
        Ok(val) => {
            if eff.is_machine() {
                print_json_value(&val, &eff);
            } else if let Ok(rep) = serde_json::from_value::<RecompBuildImporterReport>(val) {
                let (badge, tone) = if rep.dry_run {
                    ("DRY RUN", Tone::Info)
                } else if rep.ok {
                    ("OK", Tone::Ok)
                } else {
                    ("FAILED", Tone::Err)
                };
                let mut blocks = vec![
                    Block::header_with_badge("Build Importer", None, badge, tone),
                    Block::Fields(vec![
                        (
                            "OK".to_string(),
                            if rep.ok {
                                Cell::ok("yes")
                            } else {
                                Cell::err("no")
                            },
                        ),
                        (
                            "Dry Run".to_string(),
                            Cell::plain(if rep.dry_run { "yes" } else { "no" }),
                        ),
                        ("Generator".to_string(), opt_cell(rep.generator.as_deref())),
                        ("Build Dir".to_string(), Cell::plain(&rep.build_dir)),
                        ("Binary".to_string(), opt_cell(rep.binary_path.as_deref())),
                    ]),
                ];
                if !rep.planned_commands.is_empty() {
                    blocks.push(Block::List {
                        title: Some("Planned Commands".to_string()),
                        items: rep
                            .planned_commands
                            .iter()
                            .map(|s| Cell::plain(s.as_str()))
                            .collect(),
                    });
                }
                if !rep.notes.is_empty() {
                    blocks.push(Block::List {
                        title: Some("Notes".to_string()),
                        items: rep.notes.iter().map(|s| Cell::muted(s.as_str())).collect(),
                    });
                }
                if !rep.warnings.is_empty() {
                    blocks.push(Block::List {
                        title: Some("Warnings".to_string()),
                        items: rep
                            .warnings
                            .iter()
                            .map(|s| Cell::warn(s.as_str()))
                            .collect(),
                    });
                }
                print_blocks(&blocks, &eff);
            }
            exit_code(EXIT_OK)
        }
        Err(e) => {
            print_error("recomp build-importer", &e.to_string(), None, &eff);
            exit_code(EXIT_FAIL)
        }
    }
}

fn cmd_probe(args: &[&str], ctx: &AgentContext, out: &OutputContext) -> ExitCode {
    let mut params = serde_json::Map::new();
    let mut inputs: Vec<String> = Vec::new();
    let mut local_json = false;
    let mut i = 0;
    while i < args.len() {
        let arg = args[i];
        if arg == "--json" {
            local_json = true;
            i += 1;
        } else if let Some(ok) = apply_recomp_env_flag(args, &mut i, &mut params, "probe", out) {
            if !ok {
                return exit_code(EXIT_USAGE);
            }
        } else if arg.starts_with('-') {
            print_error(
                "recomp probe",
                &format!("unexpected argument {arg:?}"),
                None,
                &effective_out(out, local_json),
            );
            return exit_code(EXIT_USAGE);
        } else {
            inputs.push(arg.to_string());
            i += 1;
        }
    }
    let eff = effective_out(out, local_json);
    if inputs.is_empty() {
        print_error("recomp probe", "missing <input>...", None, &eff);
        return exit_code(EXIT_USAGE);
    }
    params.insert("inputs".into(), json!(inputs));
    match call_tool(ctx, "recomp.probe", Value::Object(params)) {
        Ok(val) => {
            let ok = val.get("ok").and_then(Value::as_bool).unwrap_or(false);
            if eff.is_machine() {
                print_json_value(&val, &eff);
            } else if let Ok(rep) = serde_json::from_value::<RecompProbeReport>(val) {
                let rows: Vec<Vec<Cell>> = rep
                    .groups
                    .iter()
                    .map(|g| {
                        vec![
                            Cell::accent(&g.app_id),
                            Cell::plain(&g.name),
                            if g.has_base {
                                Cell::ok("yes")
                            } else {
                                Cell::warn("no")
                            },
                            Cell::plain(
                                g.latest_update_version
                                    .map(|v| v.to_string())
                                    .unwrap_or_else(|| "-".to_string()),
                            ),
                            Cell::plain(g.dlc_count.to_string()),
                        ]
                    })
                    .collect();
                let mut blocks = vec![
                    Block::header_with_badge(
                        "Recomp Probe",
                        Some(format!(
                            "{} entry(ies) across {} group(s)",
                            rep.total_entries,
                            rep.groups.len()
                        )),
                        if rep.ok { "OK" } else { "FAILED" },
                        if rep.ok { Tone::Ok } else { Tone::Err },
                    ),
                    Block::Table {
                        columns: vec![
                            Column::new("App ID").min_width(16).priority(0),
                            Column::new("Name").min_width(10).priority(1),
                            Column::new("Base").min_width(4).priority(0),
                            Column::new("Latest Update")
                                .right()
                                .min_width(6)
                                .priority(1),
                            Column::new("DLC").right().min_width(3).priority(2),
                        ],
                        rows,
                        empty_message: Some("No title groups found.".to_string()),
                    },
                ];
                if !rep.warnings.is_empty() {
                    blocks.push(Block::List {
                        title: Some("Warnings".to_string()),
                        items: rep
                            .warnings
                            .iter()
                            .map(|s| Cell::warn(s.as_str()))
                            .collect(),
                    });
                }
                print_blocks(&blocks, &eff);
            }
            if ok {
                exit_code(EXIT_OK)
            } else {
                exit_code(EXIT_FAIL)
            }
        }
        Err(e) => {
            print_error("recomp probe", &e.to_string(), None, &eff);
            exit_code(EXIT_FAIL)
        }
    }
}

fn cmd_ingest(args: &[&str], ctx: &AgentContext, out: &OutputContext) -> ExitCode {
    let mut params = serde_json::Map::new();
    let mut inputs: Vec<String> = Vec::new();
    let mut out_dir: Option<&str> = None;
    let mut local_json = false;
    let mut i = 0;

    while i < args.len() {
        let arg = args[i];
        if arg == "--json" {
            local_json = true;
            i += 1;
        } else if arg == "--fonts" {
            params.insert("extract_firmware_fonts".into(), json!(true));
            i += 1;
        } else if arg == "--dry-run" {
            params.insert("dry_run".into(), json!(true));
            i += 1;
        } else if arg == "-o" || arg == "--out" {
            if i + 1 >= args.len() {
                print_error(
                    "recomp ingest",
                    &format!("{arg} requires <work-dir>"),
                    None,
                    &effective_out(out, local_json),
                );
                return exit_code(EXIT_USAGE);
            }
            out_dir = Some(args[i + 1]);
            i += 2;
        } else if arg == "--title" {
            if i + 1 >= args.len() {
                print_error(
                    "recomp ingest",
                    "--title requires <tid>",
                    None,
                    &effective_out(out, local_json),
                );
                return exit_code(EXIT_USAGE);
            }
            params.insert("base_title_id".into(), json!(args[i + 1]));
            i += 2;
        } else if let Some(ok) = apply_recomp_env_flag(args, &mut i, &mut params, "ingest", out) {
            if !ok {
                return exit_code(EXIT_USAGE);
            }
        } else if arg.starts_with('-') {
            print_error(
                "recomp ingest",
                &format!("unexpected argument {arg:?}"),
                None,
                &effective_out(out, local_json),
            );
            return exit_code(EXIT_USAGE);
        } else {
            inputs.push(arg.to_string());
            i += 1;
        }
    }

    let eff = effective_out(out, local_json);
    let Some(out_dir) = out_dir else {
        print_error("recomp ingest", "missing -o <work-dir>", None, &eff);
        return exit_code(EXIT_USAGE);
    };
    if inputs.is_empty() {
        print_error("recomp ingest", "missing <input>...", None, &eff);
        return exit_code(EXIT_USAGE);
    }
    params.insert("inputs".into(), json!(inputs));
    params.insert("out_dir".into(), json!(out_dir));

    match call_tool(ctx, "recomp.ingest", Value::Object(params)) {
        Ok(val) => {
            if eff.is_machine() {
                print_json_value(&val, &eff);
            } else if let Ok(rep) = serde_json::from_value::<RecompIngestReport>(val) {
                let (badge, tone) = if rep.dry_run {
                    ("DRY RUN", Tone::Info)
                } else if rep.ok {
                    ("OK", Tone::Ok)
                } else {
                    ("FAILED", Tone::Err)
                };
                let modules_str = if rep.extracted_modules.is_empty() {
                    "-".to_string()
                } else {
                    rep.extracted_modules.join(", ")
                };
                let mut fields = vec![
                    (
                        "OK".to_string(),
                        if rep.ok {
                            Cell::ok("yes")
                        } else {
                            Cell::err("no")
                        },
                    ),
                    (
                        "Dry Run".to_string(),
                        Cell::plain(if rep.dry_run { "yes" } else { "no" }),
                    ),
                    (
                        "Title ID".to_string(),
                        opt_cell(rep.base_title_id.as_deref()),
                    ),
                    (
                        "Main Build ID".to_string(),
                        opt_cell(rep.main_build_id_16.as_deref()),
                    ),
                    ("NUP Path".to_string(), Cell::plain(&rep.nup_path)),
                    ("ExeFS Dir".to_string(), Cell::plain(&rep.exefs_dir)),
                    ("Modules".to_string(), Cell::plain(modules_str)),
                ];
                if let Some(fonts) = &rep.firmware_fonts_dir {
                    fields.push(("Firmware Fonts".to_string(), Cell::plain(fonts)));
                }
                let mut blocks = vec![
                    Block::header_with_badge("Recomp Ingest", None, badge, tone),
                    Block::Fields(fields),
                ];
                if !rep.planned_commands.is_empty() {
                    blocks.push(Block::List {
                        title: Some("Planned Commands".to_string()),
                        items: rep
                            .planned_commands
                            .iter()
                            .map(|s| Cell::plain(s.as_str()))
                            .collect(),
                    });
                }
                if !rep.notes.is_empty() {
                    blocks.push(Block::List {
                        title: Some("Notes".to_string()),
                        items: rep.notes.iter().map(|s| Cell::muted(s.as_str())).collect(),
                    });
                }
                if !rep.warnings.is_empty() {
                    blocks.push(Block::List {
                        title: Some("Warnings".to_string()),
                        items: rep
                            .warnings
                            .iter()
                            .map(|s| Cell::warn(s.as_str()))
                            .collect(),
                    });
                }
                print_blocks(&blocks, &eff);
            }
            exit_code(EXIT_OK)
        }
        Err(e) => {
            print_error("recomp ingest", &e.to_string(), None, &eff);
            exit_code(EXIT_FAIL)
        }
    }
}

fn cmd_survey(args: &[&str], ctx: &AgentContext, out: &OutputContext) -> ExitCode {
    let mut params = serde_json::Map::new();
    let mut work_dir: Option<&str> = None;
    let mut local_json = false;
    let mut i = 0;

    while i < args.len() {
        let arg = args[i];
        if arg == "--json" {
            local_json = true;
            i += 1;
        } else if arg == "--dry-run" {
            params.insert("dry_run".into(), json!(true));
            i += 1;
        } else if arg == "--ref" {
            if i + 1 >= args.len() {
                print_error(
                    "recomp survey",
                    "--ref requires <exefs-dir>",
                    None,
                    &effective_out(out, local_json),
                );
                return exit_code(EXIT_USAGE);
            }
            params.insert("reference_exefs_dir".into(), json!(args[i + 1]));
            i += 2;
        } else if let Some(ok) = apply_recomp_env_flag(args, &mut i, &mut params, "survey", out) {
            if !ok {
                return exit_code(EXIT_USAGE);
            }
        } else if arg.starts_with('-') || work_dir.is_some() {
            print_error(
                "recomp survey",
                &format!("unexpected argument {arg:?}"),
                None,
                &effective_out(out, local_json),
            );
            return exit_code(EXIT_USAGE);
        } else {
            work_dir = Some(arg);
            i += 1;
        }
    }

    let eff = effective_out(out, local_json);
    let Some(work_dir) = work_dir else {
        print_error("recomp survey", "missing <work-or-exefs-dir>", None, &eff);
        return exit_code(EXIT_USAGE);
    };
    params.insert("work_dir".into(), json!(work_dir));

    match call_tool(ctx, "recomp.survey", Value::Object(params)) {
        Ok(val) => {
            if eff.is_machine() {
                print_json_value(&val, &eff);
            } else if let Ok(rep) = serde_json::from_value::<RecompSurveyReport>(val) {
                let (badge, tone) = if rep.dry_run {
                    ("DRY RUN", Tone::Info)
                } else if rep.ok {
                    ("OK", Tone::Ok)
                } else {
                    ("FAILED", Tone::Err)
                };
                let rows: Vec<Vec<Cell>> = rep
                    .checklist
                    .iter()
                    .map(|item| {
                        let st = match item.status.as_str() {
                            "ok" | "done" => Cell::ok(&item.status),
                            "warn" | "todo" | "review" => Cell::warn(&item.status),
                            "fail" | "error" => Cell::err(&item.status),
                            _ => Cell::plain(&item.status),
                        };
                        vec![
                            Cell::accent(&item.area),
                            st,
                            Cell::plain(&item.summary),
                            Cell::muted(&item.next_hint),
                        ]
                    })
                    .collect();
                let mut blocks = vec![
                    Block::header_with_badge(
                        "Recomp Survey",
                        Some(rep.exefs_dir.clone()),
                        badge,
                        tone,
                    ),
                    Block::Fields(vec![
                        ("ExeFS Dir".to_string(), Cell::plain(&rep.exefs_dir)),
                        (
                            "Summary JSON".to_string(),
                            opt_cell(rep.summary_json_path.as_deref()),
                        ),
                        (
                            "Checklist Items".to_string(),
                            Cell::plain(rep.checklist.len().to_string()),
                        ),
                    ]),
                    Block::Table {
                        columns: vec![
                            Column::new("Area").min_width(8).priority(0),
                            Column::new("Status").min_width(6).priority(0),
                            Column::new("Summary").min_width(14).priority(1),
                            Column::new("Next Hint").min_width(12).priority(2),
                        ],
                        rows,
                        empty_message: Some("No checklist items.".to_string()),
                    },
                ];
                if !rep.planned_commands.is_empty() {
                    blocks.push(Block::List {
                        title: Some("Planned Commands".to_string()),
                        items: rep
                            .planned_commands
                            .iter()
                            .map(|s| Cell::plain(s.as_str()))
                            .collect(),
                    });
                }
                if !rep.warnings.is_empty() {
                    blocks.push(Block::List {
                        title: Some("Warnings".to_string()),
                        items: rep
                            .warnings
                            .iter()
                            .map(|s| Cell::warn(s.as_str()))
                            .collect(),
                    });
                }
                print_blocks(&blocks, &eff);
            }
            exit_code(EXIT_OK)
        }
        Err(e) => {
            print_error("recomp survey", &e.to_string(), None, &eff);
            exit_code(EXIT_FAIL)
        }
    }
}

fn cmd_pack(args: &[&str], ctx: &AgentContext, out: &OutputContext) -> ExitCode {
    let mut params = serde_json::Map::new();
    let mut inputs: Vec<String> = Vec::new();
    let mut local_json = false;
    let mut i = 0;

    while i < args.len() {
        let arg = args[i];
        if arg == "--json" {
            local_json = true;
            i += 1;
        } else if arg == "--any-version" {
            params.insert("any_version".into(), json!(true));
            i += 1;
        } else if arg == "--code-only" {
            params.insert("code_only".into(), json!(true));
            i += 1;
        } else if arg == "--dry-run" {
            params.insert("dry_run".into(), json!(true));
            i += 1;
        } else if arg == "--nup" {
            if i + 1 >= args.len() {
                print_error(
                    "recomp pack",
                    "--nup requires <file>",
                    None,
                    &effective_out(out, local_json),
                );
                return exit_code(EXIT_USAGE);
            }
            params.insert("nup_out".into(), json!(args[i + 1]));
            i += 2;
        } else if arg == "--update" {
            if i + 1 >= args.len() {
                print_error(
                    "recomp pack",
                    "--update requires <u32>",
                    None,
                    &effective_out(out, local_json),
                );
                return exit_code(EXIT_USAGE);
            }
            let Ok(v) = args[i + 1].parse::<u32>() else {
                print_error(
                    "recomp pack",
                    "invalid --update integer",
                    None,
                    &effective_out(out, local_json),
                );
                return exit_code(EXIT_USAGE);
            };
            params.insert("update_version".into(), json!(v));
            i += 2;
        } else if let Some(ok) = apply_recomp_env_flag(args, &mut i, &mut params, "pack", out) {
            if !ok {
                return exit_code(EXIT_USAGE);
            }
        } else if arg.starts_with('-') {
            print_error(
                "recomp pack",
                &format!("unexpected argument {arg:?}"),
                None,
                &effective_out(out, local_json),
            );
            return exit_code(EXIT_USAGE);
        } else {
            inputs.push(arg.to_string());
            i += 1;
        }
    }

    let eff = effective_out(out, local_json);
    if inputs.is_empty() {
        print_error("recomp pack", "missing <input>...", None, &eff);
        return exit_code(EXIT_USAGE);
    }
    params.insert("inputs".into(), json!(inputs));

    match call_tool(ctx, "recomp.pack", Value::Object(params)) {
        Ok(val) => {
            let ok = val.get("ok").and_then(Value::as_bool).unwrap_or(false);
            if eff.is_machine() {
                print_json_value(&val, &eff);
            } else if let Ok(rep) = serde_json::from_value::<RecompPackReport>(val) {
                let (badge, tone) = if rep.dry_run {
                    ("DRY RUN", Tone::Info)
                } else if rep.ok {
                    ("OK", Tone::Ok)
                } else {
                    ("FAILED", Tone::Err)
                };
                let mut blocks = vec![
                    Block::header_with_badge("Recomp Pack", None, badge, tone),
                    Block::Fields(vec![
                        (
                            "OK".to_string(),
                            if rep.ok {
                                Cell::ok("yes")
                            } else {
                                Cell::err("no")
                            },
                        ),
                        (
                            "Dry Run".to_string(),
                            Cell::plain(if rep.dry_run { "yes" } else { "no" }),
                        ),
                        (
                            "Exit Code".to_string(),
                            Cell::plain(rep.exit_code.to_string()),
                        ),
                        ("Pack Path".to_string(), opt_cell(rep.pack_path.as_deref())),
                    ]),
                ];
                if !rep.red_lines.is_empty() {
                    blocks.push(Block::List {
                        title: Some("Errors".to_string()),
                        items: rep
                            .red_lines
                            .iter()
                            .map(|s| Cell::err(s.as_str()))
                            .collect(),
                    });
                }
                if !rep.planned_commands.is_empty() {
                    blocks.push(Block::List {
                        title: Some("Planned Commands".to_string()),
                        items: rep
                            .planned_commands
                            .iter()
                            .map(|s| Cell::plain(s.as_str()))
                            .collect(),
                    });
                }
                if !rep.log_tail.is_empty() && (eff.verbose || !rep.ok) {
                    blocks.push(Block::List {
                        title: Some("Log Tail".to_string()),
                        items: rep
                            .log_tail
                            .iter()
                            .map(|s| Cell::muted(s.as_str()))
                            .collect(),
                    });
                }
                print_blocks(&blocks, &eff);
            }
            if ok {
                exit_code(EXIT_OK)
            } else {
                exit_code(EXIT_FAIL)
            }
        }
        Err(e) => {
            print_error("recomp pack", &e.to_string(), None, &eff);
            exit_code(EXIT_FAIL)
        }
    }
}

fn cmd_port_update(args: &[&str], ctx: &AgentContext, out: &OutputContext) -> ExitCode {
    let mut params = serde_json::Map::new();
    let mut old_dir: Option<&str> = None;
    let mut new_dir: Option<&str> = None;
    let mut project_dir: Option<&str> = None;
    let mut local_json = false;
    let mut i = 0;

    while i < args.len() {
        let arg = args[i];
        if arg == "--json" {
            local_json = true;
            i += 1;
        } else if arg == "--dry-run" {
            params.insert("dry_run".into(), json!(true));
            i += 1;
        } else if arg == "--old" {
            if i + 1 >= args.len() {
                print_error(
                    "recomp port-update",
                    "--old requires <exefs-dir>",
                    None,
                    &effective_out(out, local_json),
                );
                return exit_code(EXIT_USAGE);
            }
            old_dir = Some(args[i + 1]);
            i += 2;
        } else if arg == "--new" {
            if i + 1 >= args.len() {
                print_error(
                    "recomp port-update",
                    "--new requires <exefs-dir>",
                    None,
                    &effective_out(out, local_json),
                );
                return exit_code(EXIT_USAGE);
            }
            new_dir = Some(args[i + 1]);
            i += 2;
        } else if arg == "--project" {
            if i + 1 >= args.len() {
                print_error(
                    "recomp port-update",
                    "--project requires <dir>",
                    None,
                    &effective_out(out, local_json),
                );
                return exit_code(EXIT_USAGE);
            }
            project_dir = Some(args[i + 1]);
            i += 2;
        } else if arg == "--version" {
            if i + 1 >= args.len() {
                print_error(
                    "recomp port-update",
                    "--version requires <ver>",
                    None,
                    &effective_out(out, local_json),
                );
                return exit_code(EXIT_USAGE);
            }
            params.insert("version_label".into(), json!(args[i + 1]));
            i += 2;
        } else if let Some(ok) =
            apply_recomp_env_flag(args, &mut i, &mut params, "port-update", out)
        {
            if !ok {
                return exit_code(EXIT_USAGE);
            }
        } else {
            print_error(
                "recomp port-update",
                &format!("unexpected argument {arg:?}"),
                None,
                &effective_out(out, local_json),
            );
            return exit_code(EXIT_USAGE);
        }
    }

    let eff = effective_out(out, local_json);
    let (Some(old_d), Some(new_d), Some(proj_d)) = (old_dir, new_dir, project_dir) else {
        print_error(
            "recomp port-update",
            "--old <exefs-dir>, --new <exefs-dir>, and --project <dir> are required",
            None,
            &eff,
        );
        return exit_code(EXIT_USAGE);
    };
    params.insert("old_exefs_dir".into(), json!(old_d));
    params.insert("new_exefs_dir".into(), json!(new_d));
    params.insert("project_dir".into(), json!(proj_d));

    match call_tool(ctx, "recomp.port_update", Value::Object(params)) {
        Ok(val) => {
            if eff.is_machine() {
                print_json_value(&val, &eff);
            } else if let Ok(rep) = serde_json::from_value::<RecompPortUpdateReport>(val) {
                let (badge, tone) = if rep.dry_run {
                    ("DRY RUN", Tone::Info)
                } else if rep.ok {
                    ("OK", Tone::Ok)
                } else {
                    ("FAILED", Tone::Err)
                };
                let rows: Vec<Vec<Cell>> = rep
                    .ported_items
                    .iter()
                    .map(|item| {
                        let new_off = item
                            .new_offset
                            .map(|o| Cell::ok(format!("0x{o:X}")))
                            .unwrap_or_else(|| Cell::warn("-"));
                        vec![
                            Cell::accent(&item.id),
                            Cell::plain(&item.kind),
                            Cell::plain(&item.method),
                            Cell::plain(format!("0x{:X}", item.old_offset)),
                            new_off,
                            Cell::muted(&item.detail),
                        ]
                    })
                    .collect();
                let mut blocks = vec![
                    Block::header_with_badge("Port Update", None, badge, tone),
                    Block::Fields(vec![
                        (
                            "Old Build ID".to_string(),
                            opt_cell(rep.old_build_id_16.as_deref()),
                        ),
                        (
                            "New Build ID".to_string(),
                            opt_cell(rep.new_build_id_16.as_deref()),
                        ),
                        (
                            "Ported Sites".to_string(),
                            Cell::plain(rep.ported_items.len().to_string()),
                        ),
                        (
                            "Checks OK".to_string(),
                            Cell::ok(rep.patches_after.matched_count.to_string()),
                        ),
                        (
                            "Checks Failed".to_string(),
                            if rep.patches_after.failed_count == 0 {
                                Cell::ok("0")
                            } else {
                                Cell::err(rep.patches_after.failed_count.to_string())
                            },
                        ),
                    ]),
                    Block::Table {
                        columns: vec![
                            Column::new("ID").min_width(8).priority(0),
                            Column::new("Kind").min_width(6).priority(2),
                            Column::new("Method").min_width(8).priority(1),
                            Column::new("Old Offset").min_width(10).priority(1),
                            Column::new("New Offset").min_width(10).priority(0),
                            Column::new("Detail").min_width(10).priority(2),
                        ],
                        rows,
                        empty_message: Some("No fixed-offset patch sites to port.".to_string()),
                    },
                ];
                let snippet = rep.build_toml_snippet.trim_end();
                if !snippet.is_empty() {
                    blocks.push(Block::Section {
                        title: "Build TOML Snippet".to_string(),
                    });
                    blocks.push(Block::Raw(snippet.to_string()));
                }
                if !rep.warnings.is_empty() {
                    blocks.push(Block::List {
                        title: Some("Warnings".to_string()),
                        items: rep
                            .warnings
                            .iter()
                            .map(|s| Cell::warn(s.as_str()))
                            .collect(),
                    });
                }
                print_blocks(&blocks, &eff);
            }
            exit_code(EXIT_OK)
        }
        Err(e) => {
            print_error("recomp port-update", &e.to_string(), None, &eff);
            exit_code(EXIT_FAIL)
        }
    }
}

fn cmd_diagnose(args: &[&str], ctx: &AgentContext, out: &OutputContext) -> ExitCode {
    let mut params = serde_json::Map::new();
    let mut log_path: Option<&str> = None;
    let mut local_json = false;
    let mut i = 0;

    while i < args.len() {
        let arg = args[i];
        if arg == "--json" {
            local_json = true;
            i += 1;
        } else if arg == "--logcat" {
            if i + 1 >= args.len() {
                print_error(
                    "recomp diagnose",
                    "--logcat requires <file>",
                    None,
                    &effective_out(out, local_json),
                );
                return exit_code(EXIT_USAGE);
            }
            params.insert("logcat_path".into(), json!(args[i + 1]));
            i += 2;
        } else if arg == "--exit" {
            if i + 1 >= args.len() {
                print_error(
                    "recomp diagnose",
                    "--exit requires <file>",
                    None,
                    &effective_out(out, local_json),
                );
                return exit_code(EXIT_USAGE);
            }
            params.insert("exit_info_path".into(), json!(args[i + 1]));
            i += 2;
        } else if arg == "--tail" {
            if i + 1 >= args.len() {
                print_error(
                    "recomp diagnose",
                    "--tail requires <N>",
                    None,
                    &effective_out(out, local_json),
                );
                return exit_code(EXIT_USAGE);
            }
            let Ok(n) = args[i + 1].parse::<u32>() else {
                print_error(
                    "recomp diagnose",
                    "invalid --tail integer",
                    None,
                    &effective_out(out, local_json),
                );
                return exit_code(EXIT_USAGE);
            };
            params.insert("tail_lines".into(), json!(n));
            i += 2;
        } else if let Some(ok) = apply_recomp_env_flag(args, &mut i, &mut params, "diagnose", out) {
            if !ok {
                return exit_code(EXIT_USAGE);
            }
        } else if arg.starts_with('-') || log_path.is_some() {
            print_error(
                "recomp diagnose",
                &format!("unexpected argument {arg:?}"),
                None,
                &effective_out(out, local_json),
            );
            return exit_code(EXIT_USAGE);
        } else {
            log_path = Some(arg);
            i += 1;
        }
    }

    let eff = effective_out(out, local_json);
    let Some(log_path) = log_path else {
        print_error("recomp diagnose", "missing <log>", None, &eff);
        return exit_code(EXIT_USAGE);
    };
    params.insert("log_path".into(), json!(log_path));

    match call_tool(ctx, "recomp.diagnose", Value::Object(params)) {
        Ok(val) => {
            if eff.is_machine() {
                print_json_value(&val, &eff);
            } else if let Ok(rep) = serde_json::from_value::<RecompDiagnoseReport>(val) {
                let tone = if rep.ok { Tone::Ok } else { Tone::Warn };
                let mut fields = vec![
                    ("Verdict".to_string(), Cell::accent(&rep.verdict_label)),
                    ("Kind".to_string(), Cell::plain(&rep.verdict_kind)),
                    ("Stage".to_string(), opt_cell(rep.stage_name.as_deref())),
                    (
                        "Error Groups".to_string(),
                        Cell::plain(rep.error_group_count.to_string()),
                    ),
                ];
                if let Some(s) = &rep.verdict_sentence {
                    fields.push(("Summary".to_string(), Cell::plain(s)));
                }
                if let Some(c) = &rep.verdict_cause {
                    fields.push(("Cause".to_string(), Cell::plain(c)));
                }
                let rows: Vec<Vec<Cell>> = rep
                    .recommended_actions
                    .iter()
                    .map(|act| {
                        vec![
                            Cell::accent(&act.area),
                            Cell::plain(&act.action),
                            Cell::muted(&act.reason),
                        ]
                    })
                    .collect();
                let mut blocks = vec![
                    Block::header_with_badge(
                        "Recomp Diagnose",
                        rep.stage_name.clone(),
                        rep.verdict_kind.clone(),
                        tone,
                    ),
                    Block::Fields(fields),
                    Block::Table {
                        columns: vec![
                            Column::new("Area").min_width(8).priority(0),
                            Column::new("Action").min_width(12).priority(0),
                            Column::new("Reason").min_width(12).priority(1),
                        ],
                        rows,
                        empty_message: Some("No recommended actions.".to_string()),
                    },
                ];
                if !rep.symptoms.is_empty() {
                    blocks.push(Block::List {
                        title: Some("Symptoms".to_string()),
                        items: rep
                            .symptoms
                            .iter()
                            .map(|s| Cell::warn(s.as_str()))
                            .collect(),
                    });
                }
                print_blocks(&blocks, &eff);
            }
            exit_code(EXIT_OK)
        }
        Err(e) => {
            print_error("recomp diagnose", &e.to_string(), None, &eff);
            exit_code(EXIT_FAIL)
        }
    }
}

fn cmd_next(args: &[&str], ctx: &AgentContext, out: &OutputContext) -> ExitCode {
    let mut params = serde_json::Map::new();
    let mut project_dir: Option<&str> = None;
    let mut local_json = false;
    let mut i = 0;

    while i < args.len() {
        let arg = args[i];
        if arg == "--json" {
            local_json = true;
            i += 1;
        } else if arg == "--work" {
            if i + 1 >= args.len() {
                print_error(
                    "recomp next",
                    "--work requires <dir>",
                    None,
                    &effective_out(out, local_json),
                );
                return exit_code(EXIT_USAGE);
            }
            params.insert("work_dir".into(), json!(args[i + 1]));
            i += 2;
        } else if let Some(ok) = apply_recomp_env_flag(args, &mut i, &mut params, "next", out) {
            if !ok {
                return exit_code(EXIT_USAGE);
            }
        } else if arg.starts_with('-') || project_dir.is_some() {
            print_error(
                "recomp next",
                &format!("unexpected argument {arg:?}"),
                None,
                &effective_out(out, local_json),
            );
            return exit_code(EXIT_USAGE);
        } else {
            project_dir = Some(arg);
            i += 1;
        }
    }
    if let Some(p) = project_dir {
        params.insert("project_dir".into(), json!(p));
    }

    let eff = effective_out(out, local_json);
    match call_tool(ctx, "recomp.next", Value::Object(params)) {
        Ok(val) => {
            if eff.is_machine() {
                print_json_value(&val, &eff);
            } else if let Ok(rep) = serde_json::from_value::<RecompGuideReport>(val) {
                let rows: Vec<Vec<Cell>> = rep
                    .stages
                    .iter()
                    .map(|st| {
                        let status_cell = match st.status.as_str() {
                            "done" | "ok" | "complete" => Cell::ok(&st.status),
                            "current" | "active" | "next" => Cell::info(&st.status),
                            "blocked" | "missing" => Cell::warn(&st.status),
                            _ => Cell::muted(&st.status),
                        };
                        vec![
                            Cell::accent(&st.id),
                            Cell::plain(&st.title),
                            status_cell,
                            Cell::muted(&st.detail),
                        ]
                    })
                    .collect();
                let blocks = vec![
                    Block::header_with_badge(
                        "Recomp Guide",
                        Some(format!("Next MCP tool: {}", rep.next_mcp_tool)),
                        rep.current_stage.clone(),
                        Tone::Info,
                    ),
                    Block::Fields(vec![
                        (
                            "Current Stage".to_string(),
                            Cell::accent(&rep.current_stage),
                        ),
                        ("Next MCP Tool".to_string(), Cell::plain(&rep.next_mcp_tool)),
                        ("Next Command".to_string(), Cell::info(&rep.next_command)),
                    ]),
                    Block::Table {
                        columns: vec![
                            Column::new("ID").min_width(6).priority(0),
                            Column::new("Stage").min_width(14).priority(0),
                            Column::new("Status").min_width(8).priority(0),
                            Column::new("Detail").min_width(14).priority(1),
                        ],
                        rows,
                        empty_message: Some("No stages reported.".to_string()),
                    },
                    Block::hint(format!("Run: {}", rep.next_command)),
                ];
                print_blocks(&blocks, &eff);
            }
            exit_code(EXIT_OK)
        }
        Err(e) => {
            print_error("recomp next", &e.to_string(), None, &eff);
            exit_code(EXIT_FAIL)
        }
    }
}

fn cmd_toolchain_status(args: &[&str], out: &OutputContext) -> ExitCode {
    let mut local_json = false;
    for &arg in args {
        if arg == "--json" {
            local_json = true;
        } else {
            print_error(
                "toolchain status",
                &format!("unexpected argument {arg:?}"),
                None,
                &effective_out(out, local_json),
            );
            return exit_code(EXIT_USAGE);
        }
    }

    let eff = effective_out(out, local_json);
    let paths = resolve_app_paths();
    let status = mistel_runtime::toolchain::inspect_status(&paths.config_dir, &paths.data_dir);

    if eff.is_machine() {
        let val = serde_json::to_value(&status).unwrap_or(Value::Null);
        print_json_value(&val, &eff);
        return exit_code(EXIT_OK);
    }

    let (badge_label, badge_tone, detail) = if status.ready {
        (
            "READY",
            Tone::Ok,
            "All required build tools and engine checkout are ready.",
        )
    } else {
        (
            "INCOMPLETE",
            Tone::Warn,
            "One or more required toolchain components are missing.",
        )
    };

    let bool_row = |name: &str, ok: bool, detail: &str| -> Vec<Cell> {
        vec![
            Cell::accent(name),
            if ok {
                Cell::ok("installed")
            } else {
                Cell::warn("missing")
            },
            Cell::plain(detail),
        ]
    };
    let path_row = |name: &str, p: Option<&str>| -> Vec<Cell> {
        vec![
            Cell::accent(name),
            if p.is_some() {
                Cell::ok("found")
            } else {
                Cell::warn("missing")
            },
            opt_cell(p),
        ]
    };

    let rows = vec![
        bool_row(
            "micromamba",
            status.micromamba_installed,
            if status.micromamba_installed {
                "installed"
            } else {
                "not installed"
            },
        ),
        bool_row(
            "env",
            status.env_installed,
            if status.env_installed {
                "core tools resolved"
            } else {
                "incomplete"
            },
        ),
        path_row("git", status.git_path.as_deref()),
        path_row("python", status.python_path.as_deref()),
        path_row("cmake", status.cmake_path.as_deref()),
        path_row("gcc", status.gcc_path.as_deref()),
        path_row("importer", status.importer_path.as_deref()),
        vec![
            Cell::accent("engine"),
            if status.engine_connected {
                Cell::ok("connected")
            } else {
                Cell::warn("missing")
            },
            Cell::plain(if status.engine_connected {
                "peanuts_repo ok"
            } else {
                "not connected"
            }),
        ],
        vec![
            Cell::accent("keys"),
            if status.keys_configured {
                Cell::ok("configured")
            } else {
                Cell::muted("not set")
            },
            Cell::plain(if status.keys_configured {
                "prod.keys present"
            } else {
                "optional for inspection; required for ingest/pack"
            }),
        ],
    ];

    let mut blocks = vec![
        Block::header_with_badge(
            "Managed Toolchain Status",
            Some(status.toolchain_dir.clone()),
            badge_label,
            badge_tone,
        ),
        Block::Badge {
            label: badge_label.to_string(),
            tone: badge_tone,
            detail: Some(detail.to_string()),
        },
        Block::Table {
            columns: vec![
                Column::new("Component").min_width(10).priority(0),
                Column::new("State").min_width(10).priority(0),
                Column::new("Location / Detail").min_width(14).priority(1),
            ],
            rows,
            empty_message: None,
        },
        Block::Section {
            title: "Directories".to_string(),
        },
        Block::Fields(vec![
            (
                "Toolchain Dir".to_string(),
                Cell::plain(&status.toolchain_dir),
            ),
            ("Work Root".to_string(), Cell::plain(&status.work_root)),
            (
                "Config Dir".to_string(),
                Cell::plain(paths.config_dir.display().to_string()),
            ),
            (
                "Data Dir".to_string(),
                Cell::plain(paths.data_dir.display().to_string()),
            ),
        ]),
    ];

    if !status.ready {
        blocks.push(Block::hint(
            "Run `mistel-cli recomp doctor` for detailed checks or install the managed toolchain in Mistel Studio.",
        ));
    }
    print_blocks(&blocks, &eff);
    exit_code(EXIT_OK)
}

fn cmd_toolchain_install(args: &[&str], out: &OutputContext) -> ExitCode {
    let mut engine_id: Option<String> = None;
    let mut dry_run = false;
    let mut local_json = false;
    let mut i = 0;

    while i < args.len() {
        let arg = args[i];
        if arg == "--json" {
            local_json = true;
            i += 1;
        } else if arg == "--dry-run" {
            dry_run = true;
            i += 1;
        } else if arg == "--engine" {
            let Some(&val) = args.get(i + 1) else {
                print_error(
                    "toolchain install",
                    "--engine requires <id>",
                    None,
                    &effective_out(out, local_json),
                );
                return exit_code(EXIT_USAGE);
            };
            engine_id = Some(val.trim().to_string());
            i += 2;
        } else {
            print_error(
                "toolchain install",
                &format!("unexpected argument {arg:?}"),
                None,
                &effective_out(out, local_json),
            );
            return exit_code(EXIT_USAGE);
        }
    }

    let eff = effective_out(out, local_json);
    let paths = resolve_app_paths();

    if dry_run {
        let status = mistel_runtime::toolchain::inspect_status(&paths.config_dir, &paths.data_dir);
        let steps = vec![
            "1. Download micromamba into managed toolchain folder (if absent)",
            "2. Create isolated conda-forge env (python, spirv-tools, dotnet-runtime, git, cmake, ninja, gcc)",
            "3. Install Python packer dependencies (capstone, lz4, zbic)",
            "4. Connect active engine checkout and build nximport_cli",
        ];
        if eff.is_machine() {
            print_json_value(
                &json!({
                    "ok": true,
                    "dryRun": true,
                    "engineId": engine_id.as_deref().unwrap_or("peanuts"),
                    "status": status,
                    "plannedSteps": steps,
                }),
                &eff,
            );
        } else {
            let blocks = vec![
                Block::header_with_badge(
                    "Toolchain Install Plan",
                    Some(status.toolchain_dir.clone()),
                    "DRY RUN",
                    Tone::Info,
                ),
                Block::Fields(vec![
                    (
                        "Ready Now".to_string(),
                        if status.ready {
                            Cell::ok("yes")
                        } else {
                            Cell::warn("no")
                        },
                    ),
                    (
                        "Engine".to_string(),
                        Cell::accent(engine_id.as_deref().unwrap_or("peanuts")),
                    ),
                    (
                        "Toolchain Dir".to_string(),
                        Cell::plain(&status.toolchain_dir),
                    ),
                ]),
                Block::List {
                    title: Some("Planned Stages".to_string()),
                    items: steps.into_iter().map(Cell::plain).collect(),
                },
            ];
            print_blocks(&blocks, &eff);
        }
        return exit_code(EXIT_OK);
    }

    let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let verbose = eff.verbose;
    let quiet = eff.quiet;
    let progress = std::sync::Arc::new(move |p: mistel_runtime::toolchain::ToolchainProgress| {
        if !quiet {
            eprintln!("[{}/{}] {}: {}", p.step, p.total_steps, p.stage, p.message);
        }
        if verbose {
            if let Some(line) = p.log_line {
                eprintln!("  {line}");
            }
        }
    });

    match mistel_runtime::toolchain::run_install_toolchain_blocking(
        paths.config_dir.clone(),
        paths.data_dir.clone(),
        engine_id,
        cancel,
        progress,
    ) {
        Ok(res) => {
            if eff.is_machine() {
                print_json_value(
                    &serde_json::to_value(&res).unwrap_or_else(|_| json!({})),
                    &eff,
                );
            } else {
                let (badge, tone) = if res.ok {
                    ("READY", Tone::Ok)
                } else {
                    ("INCOMPLETE", Tone::Warn)
                };
                let blocks = vec![
                    Block::header_with_badge(
                        "Managed Toolchain Installed",
                        Some(res.status.toolchain_dir.clone()),
                        badge,
                        tone,
                    ),
                    Block::Fields(vec![
                        (
                            "Ready".to_string(),
                            if res.ok {
                                Cell::ok("yes")
                            } else {
                                Cell::warn("no")
                            },
                        ),
                        (
                            "Python".to_string(),
                            opt_cell(res.status.python_path.as_deref()),
                        ),
                        (
                            "CMake".to_string(),
                            opt_cell(res.status.cmake_path.as_deref()),
                        ),
                        (
                            "Importer".to_string(),
                            opt_cell(res.status.importer_path.as_deref()),
                        ),
                    ]),
                ];
                print_blocks(&blocks, &eff);
            }
            if res.ok {
                exit_code(EXIT_OK)
            } else {
                exit_code(EXIT_FAIL)
            }
        }
        Err(msg) => {
            print_error("toolchain install", &msg, None, &eff);
            exit_code(EXIT_FAIL)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn specs_cover_all_recomp_and_toolchain_commands() {
        let all = specs();
        assert_eq!(all.len(), 13);
        assert!(all.iter().all(|s| s.group == Group::Recomp));
        assert!(all.iter().any(|s| s.path == ["toolchain", "status"]));
        assert!(all.iter().any(|s| s.path == ["toolchain", "install"]));
        assert!(all
            .iter()
            .any(|s| s.path == ["recomp", "engines"] && s.aliases.contains(&ALIAS_ENGINES_LIST)));
        assert!(all.iter().any(|s| s.path == ["recomp", "connect-engine"]
            && s.aliases.contains(&ALIAS_ENGINES_CONNECT)));
    }

    #[test]
    fn dispatch_returns_none_for_unrelated_paths() {
        let ctx = AgentContext::default();
        let out = OutputContext::plain();
        assert!(dispatch(&["lab", "targets"], &[], &ctx, &out).is_none());
    }
}
