//! Dump inspection, safe test-lab operations, and ADB device management (`dump`, `lab`, `devices`).

use std::path::PathBuf;
use std::process::ExitCode;

use mistel_core::agent::{call_tool, AgentContext, ToolError};
use mistel_core::dump::DumpReport;
use mistel_core::lab::{
    LabDiscoveryReport, LabLogsReport, LabPullReport, LabPushReport, SmokeReport, TargetKind,
};
use mistel_runtime::device::adb::{Link, Program, Reach};
use mistel_runtime::device::{self, Seen};
use mistel_runtime::studio::resolve_studio_adb_status;
use serde_json::{json, Value};

use crate::cli::{
    exit_code, resolve_app_paths, ArgSpec, CommandSpec, FlagSpec, Group, Locality, EXIT_FAIL,
    EXIT_OK, EXIT_POLICY, EXIT_PREREQ, EXIT_USAGE,
};
use crate::output::{
    print_blocks, print_error, print_json_value, Block, Cell, Column, OutputContext, OutputFormat,
    Tone,
};

const DUMP_INSPECT_ARGS: &[ArgSpec] = &[ArgSpec::required(
    "dir",
    "Path to local Switch dump directory",
)];

const LAB_PUSH_ARGS: &[ArgSpec] = &[ArgSpec::required(
    "artifact",
    "Path to verified .pnk, .mnmf, or .mncf artifact",
)];

const LAB_PUSH_FLAGS: &[FlagSpec] = &[
    FlagSpec::option("target", Some('t'), "id", "Target lab ID (required)"),
    FlagSpec::flag("dry-run", "Validate and preview push without transferring"),
];

const LAB_PULL_FLAGS: &[FlagSpec] = &[
    FlagSpec::option("target", Some('t'), "id", "Target lab ID (required)"),
    FlagSpec::option(
        "title",
        None,
        "title_id",
        "16-hex Switch Title ID (required)",
    ),
    FlagSpec::option(
        "out",
        Some('o'),
        "dir",
        "Destination folder for pulled seeds (required)",
    ),
    FlagSpec::flag("dry-run", "List seed/prewarm files without copying"),
];

const LAB_SMOKE_FLAGS: &[FlagSpec] = &[
    FlagSpec::option("target", Some('t'), "id", "Target lab ID (required)"),
    FlagSpec::option(
        "title",
        None,
        "title_id",
        "16-hex Switch Title ID (required)",
    ),
    FlagSpec::option(
        "aspect",
        None,
        "ratio",
        "Comma-separated aspect ratios (e.g. 16:9,20:9)",
    ),
    FlagSpec::option_default(
        "seconds",
        None,
        "n",
        "20",
        "Run duration in seconds per aspect",
    ),
    FlagSpec::option(
        "out",
        Some('o'),
        "dir",
        "Directory for logs and screenshots",
    ),
    FlagSpec::flag(
        "diagnose",
        "Run recomp.diagnose on saved smoke logs (requires --out)",
    ),
    FlagSpec::flag("dry-run", "Preview smoke plan without launching target"),
];

const LAB_PULL_LOGS_FLAGS: &[FlagSpec] = &[
    FlagSpec::option("target", Some('t'), "id", "Target lab ID (required)"),
    FlagSpec::option(
        "out",
        Some('o'),
        "dir",
        "Local destination directory (required)",
    ),
    FlagSpec::option(
        "title",
        None,
        "title_id",
        "Optional 16-hex Switch Title ID filter",
    ),
    FlagSpec::option_default(
        "lines",
        None,
        "n",
        "2000",
        "Maximum logcat tail lines to pull",
    ),
    FlagSpec::flag(
        "diagnose",
        "Automatically run recomp diagnose on pulled logs",
    ),
    FlagSpec::flag("dry-run", "Preview planned commands without pulling files"),
];

const ADB_OVERRIDE_FLAGS: &[FlagSpec] = &[FlagSpec::option(
    "adb",
    None,
    "path",
    "Optional adb executable or platform-tools directory override",
)];

const PAIR_ARGS: &[ArgSpec] = &[
    ArgSpec::required("address", "Device wireless pairing host:port"),
    ArgSpec::required("code", "6-digit pairing code shown on device"),
];

const CONNECT_ARGS: &[ArgSpec] = &[ArgSpec::required(
    "address",
    "Device wireless debugging host:port",
)];

pub fn specs() -> Vec<CommandSpec> {
    vec![
        CommandSpec {
            path: &["dump", "inspect"],
            aliases: &[],
            group: Group::Lab,
            summary: "Inspect a local Switch dump folder (read-only).",
            description: "Reads ExeFS NSO0 headers, Build IDs, and RomFS structure without mutating files or reading keys.",
            locality: Locality::Offline,
            args: DUMP_INSPECT_ARGS,
            flags: &[],
            examples: &["mistel-cli dump inspect ./0100000000ABC000"],
        },
        CommandSpec {
            path: &["lab", "targets"],
            aliases: &[],
            group: Group::Lab,
            summary: "Discover allowlisted test-lab targets.",
            description: "Lists Android ADB test/dev builds and desktop-local sandboxes; release builds are marked unusable.",
            locality: Locality::DeviceLab,
            args: &[],
            flags: &[],
            examples: &["mistel-cli lab targets", "mistel-cli lab targets --json"],
        },
        CommandSpec {
            path: &["lab", "push"],
            aliases: &[],
            group: Group::Lab,
            summary: "Push a verified artifact to a test-lab target.",
            description: "Validates artifact and save isolation rules, refusing release builds unconditionally.",
            locality: Locality::DeviceLab,
            args: LAB_PUSH_ARGS,
            flags: LAB_PUSH_FLAGS,
            examples: &["mistel-cli lab push ./out.pnk --target desktop-local:pc-test --dry-run"],
        },
        CommandSpec {
            path: &["lab", "pull-seeds"],
            aliases: &[],
            group: Group::Lab,
            summary: "Pull prewarm/seed files from a test-lab target.",
            description: "Copies title seed/prewarm files from an allowlisted test target into a local folder.",
            locality: Locality::DeviceLab,
            args: &[],
            flags: LAB_PULL_FLAGS,
            examples: &[
                "mistel-cli lab pull-seeds --target desktop-local:pc-test --title 0100000000ABC000 --out ./seeds",
            ],
        },
        CommandSpec {
            path: &["lab", "pull-logs"],
            aliases: &[],
            group: Group::Lab,
            summary: "Pull logcat and Peanuts runtime logs from a test-lab target.",
            description: "Pulls ADB logcat and sandbox/app logs from an allowlisted test target and optionally runs recomp.diagnose.",
            locality: Locality::DeviceLab,
            args: &[],
            flags: LAB_PULL_LOGS_FLAGS,
            examples: &[
                "mistel-cli lab pull-logs --target desktop-local:pc-test --out ./logs --diagnose",
            ],
        },
        CommandSpec {
            path: &["lab", "smoke"],
            aliases: &[],
            group: Group::Lab,
            summary: "Run an automated save-isolated smoke test.",
            description: "Executes timed aspect passes on an allowlisted test target with isolated DM_SAVE state.",
            locality: Locality::DeviceLab,
            args: &[],
            flags: LAB_SMOKE_FLAGS,
            examples: &[
                "mistel-cli lab smoke --target desktop-local:pc-test --title 0100000000ABC000 --aspect 16:9,20:9 --dry-run",
            ],
        },
        CommandSpec {
            path: &["devices", "adb-status"],
            aliases: &[],
            group: Group::Lab,
            summary: "Check resolved ADB executable and search paths.",
            description: "Reports whether ADB was found, whether it is managed by Mistel, and all searched locations.",
            locality: Locality::Offline,
            args: &[],
            flags: ADB_OVERRIDE_FLAGS,
            examples: &["mistel-cli devices adb-status", "mistel-cli devices adb-status --json"],
        },
        CommandSpec {
            path: &["devices", "list"],
            aliases: &[],
            group: Group::Lab,
            summary: "List connected ADB devices and wireless mDNS offers.",
            description: "Queries connected USB/wireless Android devices, installed Peanuts builds, and mDNS wireless debugging targets.",
            locality: Locality::DeviceLab,
            args: &[],
            flags: ADB_OVERRIDE_FLAGS,
            examples: &["mistel-cli devices list", "mistel-cli devices list --json"],
        },
        CommandSpec {
            path: &["devices", "pair"],
            aliases: &[],
            group: Group::Lab,
            summary: "Pair a wireless ADB device using its 6-digit code.",
            description: "Runs `adb pair <address> <code>` and attempts to auto-connect via mDNS.",
            locality: Locality::DeviceLab,
            args: PAIR_ARGS,
            flags: ADB_OVERRIDE_FLAGS,
            examples: &["mistel-cli devices pair <device-ip>:37123 123456"],
        },
        CommandSpec {
            path: &["devices", "connect"],
            aliases: &[],
            group: Group::Lab,
            summary: "Connect to a wireless ADB debugging endpoint.",
            description: "Runs `adb connect <address>` for wireless debugging or tcpip targets.",
            locality: Locality::DeviceLab,
            args: CONNECT_ARGS,
            flags: ADB_OVERRIDE_FLAGS,
            examples: &["mistel-cli devices connect <device-ip>:<port>"],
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
        ["dump", "inspect"] => Some(cmd_dump_inspect(args, ctx, out)),
        ["lab", "targets"] => Some(cmd_lab_targets(args, ctx, out)),
        ["lab", "push"] => Some(cmd_lab_push(args, ctx, out)),
        ["lab", "pull-seeds"] => Some(cmd_lab_pull_seeds(args, ctx, out)),
        ["lab", "pull-logs"] => Some(cmd_lab_pull_logs(args, ctx, out)),
        ["lab", "smoke"] => Some(cmd_lab_smoke(args, ctx, out)),
        ["devices", "adb-status"] => Some(cmd_devices_adb_status(args, out)),
        ["devices", "list"] => Some(cmd_devices_list(args, out)),
        ["devices", "pair"] => Some(cmd_devices_pair(args, out)),
        ["devices", "connect"] => Some(cmd_devices_connect(args, out)),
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

fn opt_cell(val: Option<&str>) -> Cell {
    match val {
        Some(v) if !v.trim().is_empty() => Cell::plain(v),
        _ => Cell::muted("-"),
    }
}

fn is_policy_refusal(err: &ToolError) -> bool {
    if matches!(err, ToolError::Forbidden(_)) {
        return true;
    }
    let msg = err.to_string().to_ascii_lowercase();
    msg.contains("release build")
        || msg.contains("dev.nxnative.android.peanuts")
        || msg.contains("not an allowlisted")
}

fn kind_label(kind: TargetKind) -> &'static str {
    match kind {
        TargetKind::AndroidAdb => "android-adb",
        TargetKind::DesktopLocal => "desktop-local",
    }
}

fn resolve_adb_from_env(
    adb_override: Option<&str>,
) -> (Option<PathBuf>, mistel_runtime::studio::StudioAdbStatus) {
    let paths = resolve_app_paths();
    let settings = mistel_runtime::settings::load(&paths.config_dir).unwrap_or_default();
    let managed_dir = mistel_runtime::device::install::managed_dir(&paths.data_dir);
    let chosen = adb_override
        .map(|s| PathBuf::from(s.trim()))
        .filter(|p| !p.as_os_str().is_empty())
        .or(settings.adb_path);
    resolve_studio_adb_status(chosen.as_deref(), Some(&managed_dir))
}

fn emit_missing_adb(
    cmd: &str,
    adb_status: &mistel_runtime::studio::StudioAdbStatus,
    eff: &OutputContext,
) -> ExitCode {
    let msg = "ADB executable not found";
    let hint = "Install Android Platform Tools, set MISTEL_ADB, or add adb to PATH.";
    if eff.is_machine() {
        let val = json!({
            "ok": false,
            "command": cmd,
            "error": msg,
            "hint": hint,
            "adb": adb_status,
        });
        print_json_value(&val, eff);
    } else {
        print_error(cmd, msg, Some(hint), eff);
    }
    exit_code(EXIT_PREREQ)
}

fn cmd_dump_inspect(args: &[&str], ctx: &AgentContext, out: &OutputContext) -> ExitCode {
    let mut dir: Option<&str> = None;
    let mut local_json = false;
    for &arg in args {
        if arg == "--json" {
            local_json = true;
        } else if arg.starts_with('-') || dir.is_some() {
            print_error(
                "dump inspect",
                &format!("unexpected argument {arg:?}"),
                None,
                &effective_out(out, local_json),
            );
            return exit_code(EXIT_USAGE);
        } else {
            dir = Some(arg);
        }
    }
    let eff = effective_out(out, local_json);
    let Some(dir) = dir else {
        print_error("dump inspect", "missing <dir>", None, &eff);
        return exit_code(EXIT_USAGE);
    };

    match call_tool(ctx, "dump.inspect", json!({ "dir": dir })) {
        Ok(val) => {
            if eff.is_machine() {
                print_json_value(&val, &eff);
            } else if let Ok(rep) = serde_json::from_value::<DumpReport>(val) {
                let main_bid = rep
                    .main_build_id_16
                    .as_deref()
                    .or(rep.main_build_id_short.as_deref())
                    .unwrap_or("none");
                let mut fields = vec![
                    (
                        "Path".to_string(),
                        Cell::plain(rep.path.display().to_string()),
                    ),
                    (
                        "Title ID".to_string(),
                        Cell::accent(rep.title_id.as_deref().unwrap_or("unknown")),
                    ),
                    ("Main Build ID".to_string(), Cell::plain(main_bid)),
                    (
                        "ExeFS".to_string(),
                        if rep.exefs_present {
                            Cell::ok("present")
                        } else {
                            Cell::warn("missing")
                        },
                    ),
                    (
                        "RomFS".to_string(),
                        Cell::plain(format!(
                            "present={}, files={}, dirs={}, bytes={}",
                            rep.romfs.present,
                            rep.romfs.file_count,
                            rep.romfs.dir_count,
                            rep.romfs.total_bytes
                        )),
                    ),
                ];
                if let Some(hint) = &rep.romfs.engine_hint {
                    fields.push(("Engine Hint".to_string(), Cell::info(hint)));
                }

                let rows: Vec<Vec<Cell>> = rep
                    .modules
                    .iter()
                    .map(|m| {
                        let bid = m
                            .build_id_16
                            .as_deref()
                            .or(m.build_id_short.as_deref())
                            .unwrap_or("-");
                        vec![
                            Cell::accent(&m.name),
                            Cell::plain(m.size.to_string()),
                            Cell::plain(if m.is_nso { "yes" } else { "no" }),
                            if m.header_valid {
                                Cell::ok("yes")
                            } else {
                                Cell::warn("no")
                            },
                            Cell::plain(if m.uncompressed { "yes" } else { "no" }),
                            Cell::plain(bid),
                        ]
                    })
                    .collect();

                let mut blocks = vec![
                    Block::header_with_badge(
                        "Dump Inspection",
                        Some(rep.path.display().to_string()),
                        if rep.exefs_present {
                            "EXEFS OK"
                        } else {
                            "NO EXEFS"
                        },
                        if rep.exefs_present {
                            Tone::Ok
                        } else {
                            Tone::Warn
                        },
                    ),
                    Block::Fields(fields),
                    Block::Section {
                        title: "ExeFS Modules".to_string(),
                    },
                    Block::Table {
                        columns: vec![
                            Column::new("Module").min_width(8).priority(0),
                            Column::new("Bytes").right().min_width(6).priority(1),
                            Column::new("NSO").min_width(3).priority(2),
                            Column::new("Valid").min_width(5).priority(1),
                            Column::new("Uncomp").min_width(6).priority(2),
                            Column::new("Build ID").min_width(16).priority(0),
                        ],
                        rows,
                        empty_message: Some("No ExeFS modules found.".to_string()),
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
            print_error("dump inspect", &e.to_string(), None, &eff);
            exit_code(EXIT_FAIL)
        }
    }
}

fn cmd_lab_targets(args: &[&str], ctx: &AgentContext, out: &OutputContext) -> ExitCode {
    let mut local_json = false;
    for &arg in args {
        if arg == "--json" {
            local_json = true;
        } else {
            print_error(
                "lab targets",
                &format!("unexpected argument {arg:?}"),
                None,
                &effective_out(out, local_json),
            );
            return exit_code(EXIT_USAGE);
        }
    }
    let eff = effective_out(out, local_json);
    match call_tool(ctx, "lab.targets", json!({})) {
        Ok(val) => {
            if eff.is_machine() {
                print_json_value(&val, &eff);
            } else if let Ok(rep) = serde_json::from_value::<LabDiscoveryReport>(val) {
                let usable_count = rep.targets.iter().filter(|t| t.usable).count();
                let rows: Vec<Vec<Cell>> = rep
                    .targets
                    .iter()
                    .map(|t| {
                        vec![
                            Cell::accent(&t.id),
                            Cell::plain(kind_label(t.kind)),
                            Cell::plain(&t.arch),
                            if t.usable {
                                Cell::ok("yes")
                            } else {
                                Cell::warn("no")
                            },
                            Cell::plain(&t.target),
                            opt_cell(t.reason.as_deref()),
                        ]
                    })
                    .collect();
                let mut blocks = vec![
                    Block::header_with_badge(
                        "Lab Targets",
                        Some(format!("{} target(s) discovered", rep.targets.len())),
                        format!("{usable_count} USABLE"),
                        if usable_count > 0 {
                            Tone::Ok
                        } else {
                            Tone::Warn
                        },
                    ),
                    Block::Table {
                        columns: vec![
                            Column::new("ID").min_width(12).priority(0),
                            Column::new("Kind").min_width(11).priority(1),
                            Column::new("Arch").min_width(6).priority(2),
                            Column::new("Usable").min_width(6).priority(0),
                            Column::new("Target").min_width(10).priority(2),
                            Column::new("Reason").min_width(10).priority(1),
                        ],
                        rows,
                        empty_message: Some("No lab targets found.".to_string()),
                    },
                ];
                if !rep.diagnostics.is_empty() {
                    blocks.push(Block::List {
                        title: Some("Diagnostics".to_string()),
                        items: rep
                            .diagnostics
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
            print_error("lab targets", &e.to_string(), None, &eff);
            exit_code(EXIT_FAIL)
        }
    }
}

fn cmd_lab_push(args: &[&str], ctx: &AgentContext, out: &OutputContext) -> ExitCode {
    let mut artifact: Option<&str> = None;
    let mut target: Option<&str> = None;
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
        } else if arg == "--target" || arg == "-t" {
            if i + 1 >= args.len() {
                print_error(
                    "lab push",
                    &format!("{arg} requires <id>"),
                    None,
                    &effective_out(out, local_json),
                );
                return exit_code(EXIT_USAGE);
            }
            target = Some(args[i + 1]);
            i += 2;
        } else if arg.starts_with('-') || artifact.is_some() {
            print_error(
                "lab push",
                &format!("unexpected argument {arg:?}"),
                None,
                &effective_out(out, local_json),
            );
            return exit_code(EXIT_USAGE);
        } else {
            artifact = Some(arg);
            i += 1;
        }
    }

    let eff = effective_out(out, local_json);
    let Some(artifact) = artifact else {
        print_error("lab push", "missing <artifact>", None, &eff);
        return exit_code(EXIT_USAGE);
    };
    let Some(target) = target else {
        print_error("lab push", "missing --target <id>", None, &eff);
        return exit_code(EXIT_USAGE);
    };

    match call_tool(
        ctx,
        "lab.push_artifact",
        json!({
            "target": target,
            "artifact": artifact,
            "dry_run": dry_run
        }),
    ) {
        Ok(val) => {
            if eff.is_machine() {
                print_json_value(&val, &eff);
            } else if let Ok(rep) = serde_json::from_value::<LabPushReport>(val) {
                let (badge, tone) = if rep.dry_run {
                    ("DRY RUN", Tone::Info)
                } else if rep.pushed {
                    ("PUSHED", Tone::Ok)
                } else if rep.ok {
                    ("OK", Tone::Ok)
                } else {
                    ("FAILED", Tone::Err)
                };
                let blocks = vec![
                    Block::header_with_badge("Lab Push", Some(rep.target_id.clone()), badge, tone),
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
                            "Target".to_string(),
                            Cell::accent(format!("{} ({})", rep.target_id, kind_label(rep.kind))),
                        ),
                        (
                            "Artifact".to_string(),
                            Cell::plain(format!(
                                "{} ({}, {} bytes)",
                                rep.artifact_path, rep.artifact_kind, rep.bytes
                            )),
                        ),
                        ("SHA-256".to_string(), Cell::plain(&rep.sha256)),
                        ("Destination".to_string(), Cell::plain(&rep.destination)),
                        (
                            "Save Isolation".to_string(),
                            Cell::ok(format!(
                                "{} ({})",
                                rep.save_isolation.env_var, rep.save_isolation.strategy
                            )),
                        ),
                        ("Note".to_string(), Cell::muted(&rep.note)),
                    ]),
                ];
                print_blocks(&blocks, &eff);
            }
            exit_code(EXIT_OK)
        }
        Err(e) => {
            let code = if is_policy_refusal(&e) {
                EXIT_POLICY
            } else {
                EXIT_FAIL
            };
            print_error("lab push", &e.to_string(), None, &eff);
            exit_code(code)
        }
    }
}

fn cmd_lab_pull_seeds(args: &[&str], ctx: &AgentContext, out: &OutputContext) -> ExitCode {
    let mut target: Option<&str> = None;
    let mut title_id: Option<&str> = None;
    let mut out_dir: Option<&str> = None;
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
        } else if arg == "--target" || arg == "-t" {
            if i + 1 >= args.len() {
                print_error(
                    "lab pull-seeds",
                    &format!("{arg} requires <id>"),
                    None,
                    &effective_out(out, local_json),
                );
                return exit_code(EXIT_USAGE);
            }
            target = Some(args[i + 1]);
            i += 2;
        } else if arg == "--title" {
            if i + 1 >= args.len() {
                print_error(
                    "lab pull-seeds",
                    "--title requires <title_id>",
                    None,
                    &effective_out(out, local_json),
                );
                return exit_code(EXIT_USAGE);
            }
            title_id = Some(args[i + 1]);
            i += 2;
        } else if arg == "--out" || arg == "-o" {
            if i + 1 >= args.len() {
                print_error(
                    "lab pull-seeds",
                    &format!("{arg} requires <dir>"),
                    None,
                    &effective_out(out, local_json),
                );
                return exit_code(EXIT_USAGE);
            }
            out_dir = Some(args[i + 1]);
            i += 2;
        } else {
            print_error(
                "lab pull-seeds",
                &format!("unexpected argument {arg:?}"),
                None,
                &effective_out(out, local_json),
            );
            return exit_code(EXIT_USAGE);
        }
    }

    let eff = effective_out(out, local_json);
    let Some(target) = target else {
        print_error("lab pull-seeds", "missing --target <id>", None, &eff);
        return exit_code(EXIT_USAGE);
    };
    let Some(title_id) = title_id else {
        print_error("lab pull-seeds", "missing --title <title_id>", None, &eff);
        return exit_code(EXIT_USAGE);
    };
    let Some(out_dir) = out_dir else {
        print_error("lab pull-seeds", "missing --out <dir>", None, &eff);
        return exit_code(EXIT_USAGE);
    };

    match call_tool(
        ctx,
        "lab.pull_seeds",
        json!({
            "target": target,
            "title_id": title_id,
            "out_dir": out_dir,
            "dry_run": dry_run
        }),
    ) {
        Ok(val) => {
            if eff.is_machine() {
                print_json_value(&val, &eff);
            } else if let Ok(rep) = serde_json::from_value::<LabPullReport>(val) {
                let (badge, tone) = if rep.dry_run {
                    ("DRY RUN", Tone::Info)
                } else if rep.ok {
                    ("OK", Tone::Ok)
                } else {
                    ("FAILED", Tone::Err)
                };
                let rows: Vec<Vec<Cell>> = rep
                    .files
                    .iter()
                    .map(|f| {
                        let st = match f.status.as_str() {
                            "pulled" => Cell::ok(&f.status),
                            "skipped_unchanged" => Cell::muted(&f.status),
                            _ => Cell::info(&f.status),
                        };
                        vec![
                            Cell::accent(&f.name),
                            st,
                            Cell::plain(f.bytes.to_string()),
                            Cell::plain(&f.local_path),
                        ]
                    })
                    .collect();
                let blocks = vec![
                    Block::header_with_badge(
                        "Lab Pull Seeds",
                        Some(format!("{} ({})", rep.target_id, rep.title_id)),
                        badge,
                        tone,
                    ),
                    Block::Fields(vec![
                        (
                            "Target".to_string(),
                            Cell::accent(format!("{} ({})", rep.target_id, kind_label(rep.kind))),
                        ),
                        ("Title ID".to_string(), Cell::plain(&rep.title_id)),
                        ("Out Dir".to_string(), Cell::plain(&rep.out_dir)),
                        (
                            "Summary".to_string(),
                            Cell::plain(format!(
                                "pulled={}, skipped={}, total={}",
                                rep.pulled_count,
                                rep.skipped_count,
                                rep.files.len()
                            )),
                        ),
                        ("Note".to_string(), Cell::muted(&rep.note)),
                    ]),
                    Block::Table {
                        columns: vec![
                            Column::new("File").min_width(10).priority(0),
                            Column::new("Status").min_width(8).priority(0),
                            Column::new("Bytes").right().min_width(5).priority(1),
                            Column::new("Local Path").min_width(14).priority(2),
                        ],
                        rows,
                        empty_message: Some("No seed files found.".to_string()),
                    },
                ];
                print_blocks(&blocks, &eff);
            }
            exit_code(EXIT_OK)
        }
        Err(e) => {
            let code = if is_policy_refusal(&e) {
                EXIT_POLICY
            } else {
                EXIT_FAIL
            };
            print_error("lab pull-seeds", &e.to_string(), None, &eff);
            exit_code(code)
        }
    }
}

fn cmd_lab_pull_logs(args: &[&str], ctx: &AgentContext, out: &OutputContext) -> ExitCode {
    let mut target: Option<&str> = None;
    let mut out_dir: Option<&str> = None;
    let mut title_id: Option<&str> = None;
    let mut lines: Option<u32> = None;
    let mut diagnose = false;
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
        } else if arg == "--diagnose" {
            diagnose = true;
            i += 1;
        } else if arg == "--target" || arg == "-t" {
            let Some(&val) = args.get(i + 1) else {
                print_error(
                    "lab pull-logs",
                    &format!("{arg} requires <id>"),
                    None,
                    &effective_out(out, local_json),
                );
                return exit_code(EXIT_USAGE);
            };
            target = Some(val);
            i += 2;
        } else if arg == "--out" || arg == "-o" {
            let Some(&val) = args.get(i + 1) else {
                print_error(
                    "lab pull-logs",
                    &format!("{arg} requires <dir>"),
                    None,
                    &effective_out(out, local_json),
                );
                return exit_code(EXIT_USAGE);
            };
            out_dir = Some(val);
            i += 2;
        } else if arg == "--title" {
            let Some(&val) = args.get(i + 1) else {
                print_error(
                    "lab pull-logs",
                    "--title requires <title_id>",
                    None,
                    &effective_out(out, local_json),
                );
                return exit_code(EXIT_USAGE);
            };
            title_id = Some(val);
            i += 2;
        } else if arg == "--lines" {
            let Some(&val) = args.get(i + 1) else {
                print_error(
                    "lab pull-logs",
                    "--lines requires <n>",
                    None,
                    &effective_out(out, local_json),
                );
                return exit_code(EXIT_USAGE);
            };
            match val.parse::<u32>() {
                Ok(n) if n > 0 => lines = Some(n),
                _ => {
                    print_error(
                        "lab pull-logs",
                        "--lines must be a positive integer",
                        None,
                        &effective_out(out, local_json),
                    );
                    return exit_code(EXIT_USAGE);
                }
            }
            i += 2;
        } else {
            print_error(
                "lab pull-logs",
                &format!("unexpected argument {arg:?}"),
                None,
                &effective_out(out, local_json),
            );
            return exit_code(EXIT_USAGE);
        }
    }

    let eff = effective_out(out, local_json);
    let Some(target) = target else {
        print_error("lab pull-logs", "missing --target <id>", None, &eff);
        return exit_code(EXIT_USAGE);
    };
    let Some(out_dir) = out_dir else {
        print_error("lab pull-logs", "missing --out <dir>", None, &eff);
        return exit_code(EXIT_USAGE);
    };

    let mut params = serde_json::Map::new();
    params.insert("target_id".to_string(), json!(target));
    params.insert("out_dir".to_string(), json!(out_dir));
    if let Some(tid) = title_id {
        params.insert("title_id".to_string(), json!(tid));
    }
    if let Some(l) = lines {
        params.insert("lines".to_string(), json!(l));
    }
    params.insert("dry_run".to_string(), json!(dry_run));
    params.insert("diagnose".to_string(), json!(diagnose));

    match call_tool(ctx, "lab.pull_logs", Value::Object(params)) {
        Ok(val) => {
            if eff.is_machine() {
                print_json_value(&val, &eff);
            } else if let Ok(rep) = serde_json::from_value::<LabLogsReport>(val.clone()) {
                let (badge, tone) = if rep.dry_run {
                    ("DRY RUN", Tone::Info)
                } else if rep.ok {
                    ("OK", Tone::Ok)
                } else {
                    ("EMPTY", Tone::Warn)
                };
                let rows: Vec<Vec<Cell>> = rep
                    .files
                    .iter()
                    .map(|f| {
                        vec![
                            Cell::accent(&f.name),
                            Cell::info(&f.status),
                            Cell::plain(f.bytes.to_string()),
                            Cell::plain(&f.local_path),
                        ]
                    })
                    .collect();
                let mut blocks = vec![
                    Block::header_with_badge(
                        "Lab Pull Logs",
                        Some(rep.target_id.clone()),
                        badge,
                        tone,
                    ),
                    Block::Fields(vec![
                        ("Target".to_string(), Cell::accent(&rep.target_id)),
                        ("Out Dir".to_string(), Cell::plain(&rep.out_dir)),
                        ("Logcat".to_string(), opt_cell(rep.logcat_path.as_deref())),
                        (
                            "Game Log".to_string(),
                            opt_cell(rep.game_log_path.as_deref()),
                        ),
                    ]),
                    Block::Table {
                        columns: vec![
                            Column::new("File").min_width(10).priority(0),
                            Column::new("Status").min_width(8).priority(0),
                            Column::new("Bytes").right().min_width(5).priority(1),
                            Column::new("Local Path").min_width(14).priority(2),
                        ],
                        rows,
                        empty_message: Some("No log files found.".to_string()),
                    },
                ];
                if let Some(verdict) = val
                    .get("diagnosis")
                    .and_then(|d| d.get("verdictLabel"))
                    .and_then(Value::as_str)
                {
                    blocks.push(Block::Section {
                        title: "Diagnosis".to_string(),
                    });
                    blocks.push(Block::Fields(vec![(
                        "Verdict".to_string(),
                        Cell::warn(verdict),
                    )]));
                }
                print_blocks(&blocks, &eff);
            }
            exit_code(EXIT_OK)
        }
        Err(e) => {
            let code = if is_policy_refusal(&e) {
                EXIT_POLICY
            } else {
                EXIT_FAIL
            };
            print_error("lab pull-logs", &e.to_string(), None, &eff);
            exit_code(code)
        }
    }
}

fn cmd_lab_smoke(args: &[&str], ctx: &AgentContext, out: &OutputContext) -> ExitCode {
    let mut target: Option<&str> = None;
    let mut title_id: Option<&str> = None;
    let mut aspects: Vec<String> = Vec::new();
    let mut seconds: Option<u32> = None;
    let mut out_dir: Option<&str> = None;
    let mut diagnose = false;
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
        } else if arg == "--diagnose" {
            diagnose = true;
            i += 1;
        } else if arg == "--target" || arg == "-t" {
            if i + 1 >= args.len() {
                print_error(
                    "lab smoke",
                    &format!("{arg} requires <id>"),
                    None,
                    &effective_out(out, local_json),
                );
                return exit_code(EXIT_USAGE);
            }
            target = Some(args[i + 1]);
            i += 2;
        } else if arg == "--title" {
            if i + 1 >= args.len() {
                print_error(
                    "lab smoke",
                    "--title requires <title_id>",
                    None,
                    &effective_out(out, local_json),
                );
                return exit_code(EXIT_USAGE);
            }
            title_id = Some(args[i + 1]);
            i += 2;
        } else if arg == "--aspect" || arg == "--aspects" {
            if i + 1 >= args.len() {
                print_error(
                    "lab smoke",
                    &format!("{arg} requires <ratio[,ratio...]>"),
                    None,
                    &effective_out(out, local_json),
                );
                return exit_code(EXIT_USAGE);
            }
            for part in args[i + 1].split(',') {
                let a = part.trim();
                if !a.is_empty() {
                    aspects.push(a.to_string());
                }
            }
            i += 2;
        } else if arg == "--seconds" {
            if i + 1 >= args.len() {
                print_error(
                    "lab smoke",
                    "--seconds requires <n>",
                    None,
                    &effective_out(out, local_json),
                );
                return exit_code(EXIT_USAGE);
            }
            match args[i + 1].parse::<u32>() {
                Ok(s) if s >= 1 => seconds = Some(s),
                _ => {
                    print_error(
                        "lab smoke",
                        "--seconds must be a positive integer",
                        None,
                        &effective_out(out, local_json),
                    );
                    return exit_code(EXIT_USAGE);
                }
            }
            i += 2;
        } else if arg == "--out" || arg == "-o" {
            if i + 1 >= args.len() {
                print_error(
                    "lab smoke",
                    &format!("{arg} requires <dir>"),
                    None,
                    &effective_out(out, local_json),
                );
                return exit_code(EXIT_USAGE);
            }
            out_dir = Some(args[i + 1]);
            i += 2;
        } else {
            print_error(
                "lab smoke",
                &format!("unexpected argument {arg:?}"),
                None,
                &effective_out(out, local_json),
            );
            return exit_code(EXIT_USAGE);
        }
    }

    let eff = effective_out(out, local_json);
    let Some(target) = target else {
        print_error("lab smoke", "missing --target <id>", None, &eff);
        return exit_code(EXIT_USAGE);
    };
    let Some(title_id) = title_id else {
        print_error("lab smoke", "missing --title <title_id>", None, &eff);
        return exit_code(EXIT_USAGE);
    };

    let mut params = serde_json::Map::new();
    params.insert("target_id".to_string(), json!(target));
    params.insert("title_id".to_string(), json!(title_id));
    if !aspects.is_empty() {
        params.insert("aspects".to_string(), json!(aspects));
    }
    if let Some(s) = seconds {
        params.insert("seconds".to_string(), json!(s));
    }
    if let Some(out_d) = out_dir {
        params.insert("out_dir".to_string(), json!(out_d));
    }
    params.insert("dry_run".to_string(), json!(dry_run));

    match call_tool(ctx, "lab.run_smoke", Value::Object(params)) {
        Ok(mut val) => {
            let mut diag_val: Option<Value> = None;
            if diagnose && !dry_run {
                if let Some(first_log) = val.get("runs").and_then(Value::as_array).and_then(|arr| {
                    arr.iter()
                        .find_map(|r| r.get("logPath").and_then(Value::as_str))
                }) {
                    if let Ok(d) =
                        call_tool(ctx, "recomp.diagnose", json!({ "log_path": first_log }))
                    {
                        diag_val = Some(d.clone());
                        if let Some(obj) = val.as_object_mut() {
                            obj.insert("diagnosis".to_string(), d);
                        }
                    }
                }
            }
            if eff.is_machine() {
                print_json_value(&val, &eff);
            } else if let Ok(rep) = serde_json::from_value::<SmokeReport>(val) {
                let (badge, tone) = if rep.dry_run {
                    ("DRY RUN", Tone::Info)
                } else if rep.ok {
                    ("PASS", Tone::Ok)
                } else {
                    ("FAIL", Tone::Err)
                };
                let rows: Vec<Vec<Cell>> = rep
                    .runs
                    .iter()
                    .map(|r| {
                        let fps_avg = r
                            .fps_avg
                            .map(|v| format!("{v:.1}"))
                            .unwrap_or_else(|| "-".to_string());
                        let fps_p1 = r
                            .fps_p1
                            .map(|v| format!("{v:.1}"))
                            .unwrap_or_else(|| "-".to_string());
                        vec![
                            Cell::accent(&r.aspect),
                            Cell::plain(if r.started { "yes" } else { "no" }),
                            Cell::plain(if r.stopped { "yes" } else { "no" }),
                            Cell::plain(format!("{}s", r.duration_secs)),
                            Cell::plain(fps_avg),
                            Cell::plain(fps_p1),
                            if r.missing_shaders.is_empty() {
                                Cell::ok("0")
                            } else {
                                Cell::warn(r.missing_shaders.len().to_string())
                            },
                            if r.error_lines.is_empty() {
                                Cell::ok("0")
                            } else {
                                Cell::err(r.error_lines.len().to_string())
                            },
                        ]
                    })
                    .collect();
                let mut blocks = vec![
                    Block::header_with_badge(
                        "Lab Smoke Test",
                        Some(format!("{} ({})", rep.target_id, rep.title_id)),
                        badge,
                        tone,
                    ),
                    Block::Fields(vec![
                        ("Target".to_string(), Cell::accent(&rep.target_id)),
                        ("Title ID".to_string(), Cell::plain(&rep.title_id)),
                        (
                            "Save Isolated".to_string(),
                            if rep.save_isolated {
                                Cell::ok("yes")
                            } else {
                                Cell::err("no")
                            },
                        ),
                        (
                            "Env Restored".to_string(),
                            if rep.env_restored {
                                Cell::ok("yes")
                            } else {
                                Cell::warn("no")
                            },
                        ),
                    ]),
                    Block::Table {
                        columns: vec![
                            Column::new("Aspect").min_width(6).priority(0),
                            Column::new("Start").min_width(5).priority(2),
                            Column::new("Stop").min_width(4).priority(2),
                            Column::new("Dur").right().min_width(4).priority(1),
                            Column::new("Avg FPS").right().min_width(7).priority(0),
                            Column::new("P1 FPS").right().min_width(6).priority(1),
                            Column::new("MissSh").right().min_width(6).priority(1),
                            Column::new("Errors").right().min_width(6).priority(0),
                        ],
                        rows,
                        empty_message: Some("No smoke aspect runs recorded.".to_string()),
                    },
                ];
                if let Some(ref d) = diag_val {
                    if let Some(verdict) = d.get("verdictLabel").and_then(Value::as_str) {
                        blocks.push(Block::Section {
                            title: "Diagnosis".to_string(),
                        });
                        blocks.push(Block::Fields(vec![(
                            "Verdict".to_string(),
                            Cell::warn(verdict),
                        )]));
                    }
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
            let code = if is_policy_refusal(&e) {
                EXIT_POLICY
            } else {
                EXIT_FAIL
            };
            print_error("lab smoke", &e.to_string(), None, &eff);
            exit_code(code)
        }
    }
}

fn parse_adb_override<'a>(
    args: &'a [&'a str],
    cmd: &str,
    out: &OutputContext,
) -> Result<(Option<&'a str>, bool), ExitCode> {
    let mut adb_override: Option<&'a str> = None;
    let mut local_json = false;
    let mut i = 0;
    while i < args.len() {
        let arg = args[i];
        if arg == "--json" {
            local_json = true;
            i += 1;
        } else if arg == "--adb" {
            if i + 1 >= args.len() {
                print_error(
                    cmd,
                    "--adb requires <path>",
                    None,
                    &effective_out(out, local_json),
                );
                return Err(exit_code(EXIT_USAGE));
            }
            adb_override = Some(args[i + 1]);
            i += 2;
        } else {
            print_error(
                cmd,
                &format!("unexpected argument {arg:?}"),
                None,
                &effective_out(out, local_json),
            );
            return Err(exit_code(EXIT_USAGE));
        }
    }
    Ok((adb_override, local_json))
}

fn cmd_devices_adb_status(args: &[&str], out: &OutputContext) -> ExitCode {
    let (adb_override, local_json) = match parse_adb_override(args, "devices adb-status", out) {
        Ok(v) => v,
        Err(code) => return code,
    };
    let eff = effective_out(out, local_json);
    let (_resolved, status) = resolve_adb_from_env(adb_override);

    if eff.is_machine() {
        let val = serde_json::to_value(&status).unwrap_or(Value::Null);
        print_json_value(&val, &eff);
        return exit_code(EXIT_OK);
    }

    let (badge, tone) = if status.found {
        ("FOUND", Tone::Ok)
    } else {
        ("MISSING", Tone::Warn)
    };
    let mut blocks = vec![
        Block::header_with_badge("ADB Status", None, badge, tone),
        Block::Fields(vec![
            (
                "Found".to_string(),
                if status.found {
                    Cell::ok("yes")
                } else {
                    Cell::warn("no")
                },
            ),
            (
                "Managed".to_string(),
                if status.managed {
                    Cell::info("yes")
                } else {
                    Cell::plain("no")
                },
            ),
            ("Path".to_string(), opt_cell(status.path.as_deref())),
        ]),
    ];
    if !status.looked.is_empty() {
        blocks.push(Block::List {
            title: Some("Searched Paths".to_string()),
            items: status
                .looked
                .iter()
                .map(|s| Cell::muted(s.as_str()))
                .collect(),
        });
    }
    if !status.found {
        blocks.push(Block::hint(
            "Install Android Platform Tools, set MISTEL_ADB, or add adb to PATH.",
        ));
    }
    print_blocks(&blocks, &eff);
    exit_code(EXIT_OK)
}

fn cmd_devices_list(args: &[&str], out: &OutputContext) -> ExitCode {
    let (adb_override, local_json) = match parse_adb_override(args, "devices list", out) {
        Ok(v) => v,
        Err(code) => return code,
    };
    let eff = effective_out(out, local_json);
    let (adb_path, adb_status) = resolve_adb_from_env(adb_override);
    let Some(path) = adb_path else {
        return emit_missing_adb("devices list", &adb_status, &eff);
    };

    let prog = Program(path.clone());
    let seen = Seen::default();
    let discovery = device::discover_with(&prog, &path, adb_status.managed, &seen);

    if eff.is_machine() {
        let val = serde_json::to_value(&discovery).unwrap_or(Value::Null);
        print_json_value(&val, &eff);
        if discovery.adb.error.is_some() {
            return exit_code(EXIT_FAIL);
        }
        return exit_code(EXIT_OK);
    }

    let device_rows: Vec<Vec<Cell>> = discovery
        .devices
        .iter()
        .map(|d| {
            let reach_cell = match d.reach {
                Reach::Ready => Cell::ok("ready"),
                Reach::Unauthorized => Cell::warn("unauthorized"),
                Reach::Offline => Cell::warn("offline"),
                Reach::NoPermissions => Cell::err("no-permissions"),
                Reach::Other => Cell::muted(&d.state),
            };
            let link_str = match d.link {
                Link::Usb => "usb",
                Link::Network => "network",
                Link::Emulator => "emulator",
            };
            let builds = if d.peanuts.is_empty() {
                "-".to_string()
            } else {
                d.peanuts
                    .iter()
                    .map(|p| {
                        if p.usable {
                            format!("{} [usable]", p.package)
                        } else {
                            p.package.clone()
                        }
                    })
                    .collect::<Vec<_>>()
                    .join(", ")
            };
            vec![
                Cell::accent(&d.serial),
                reach_cell,
                Cell::plain(link_str),
                opt_cell(d.model.as_deref()),
                opt_cell(d.android.as_deref()),
                Cell::plain(builds),
            ]
        })
        .collect();

    let mdns_rows: Vec<Vec<Cell>> = discovery
        .found
        .iter()
        .map(|f| {
            vec![
                Cell::accent(&f.name),
                Cell::plain(&f.address),
                if f.pairing {
                    Cell::info("pairing")
                } else {
                    Cell::ok("connect")
                },
            ]
        })
        .collect();

    let (badge, tone) = if discovery.adb.error.is_some() {
        ("ADB ERROR", Tone::Err)
    } else {
        ("OK", Tone::Ok)
    };
    let mut fields = vec![
        (
            "ADB Path".to_string(),
            Cell::plain(path.display().to_string()),
        ),
        (
            "ADB Version".to_string(),
            opt_cell(discovery.adb.version.as_deref()),
        ),
        (
            "Managed".to_string(),
            Cell::plain(if discovery.adb.managed { "yes" } else { "no" }),
        ),
    ];
    if let Some(err) = &discovery.adb.error {
        fields.push(("Error".to_string(), Cell::err(err)));
    }

    let blocks = vec![
        Block::header_with_badge(
            "ADB Devices",
            Some(format!(
                "{} device(s), {} mDNS offer(s)",
                discovery.devices.len(),
                discovery.found.len()
            )),
            badge,
            tone,
        ),
        Block::Fields(fields),
        Block::Section {
            title: "Connected Devices".to_string(),
        },
        Block::Table {
            columns: vec![
                Column::new("Serial").min_width(12).priority(0),
                Column::new("State").min_width(8).priority(0),
                Column::new("Link").min_width(7).priority(2),
                Column::new("Model").min_width(10).priority(1),
                Column::new("Android").min_width(7).priority(2),
                Column::new("Peanuts Builds").min_width(14).priority(1),
            ],
            rows: device_rows,
            empty_message: Some("No connected ADB devices.".to_string()),
        },
        Block::Section {
            title: "Wireless mDNS Offers".to_string(),
        },
        Block::Table {
            columns: vec![
                Column::new("Service").min_width(12).priority(0),
                Column::new("Address").min_width(15).priority(0),
                Column::new("Mode").min_width(7).priority(1),
            ],
            rows: mdns_rows,
            empty_message: Some("No wireless mDNS services discovered.".to_string()),
        },
    ];
    print_blocks(&blocks, &eff);

    if discovery.adb.error.is_some() {
        exit_code(EXIT_FAIL)
    } else {
        exit_code(EXIT_OK)
    }
}

fn cmd_devices_pair(args: &[&str], out: &OutputContext) -> ExitCode {
    let mut address: Option<&str> = None;
    let mut code: Option<&str> = None;
    let mut adb_override: Option<&str> = None;
    let mut local_json = false;
    let mut i = 0;

    while i < args.len() {
        let arg = args[i];
        if arg == "--json" {
            local_json = true;
            i += 1;
        } else if arg == "--adb" {
            if i + 1 >= args.len() {
                print_error(
                    "devices pair",
                    "--adb requires <path>",
                    None,
                    &effective_out(out, local_json),
                );
                return exit_code(EXIT_USAGE);
            }
            adb_override = Some(args[i + 1]);
            i += 2;
        } else if arg.starts_with('-') {
            print_error(
                "devices pair",
                &format!("unexpected argument {arg:?}"),
                None,
                &effective_out(out, local_json),
            );
            return exit_code(EXIT_USAGE);
        } else if address.is_none() {
            address = Some(arg);
            i += 1;
        } else if code.is_none() {
            code = Some(arg);
            i += 1;
        } else {
            print_error(
                "devices pair",
                &format!("unexpected argument {arg:?}"),
                None,
                &effective_out(out, local_json),
            );
            return exit_code(EXIT_USAGE);
        }
    }

    let eff = effective_out(out, local_json);
    let Some(address) = address else {
        print_error("devices pair", "missing <address>", None, &eff);
        return exit_code(EXIT_USAGE);
    };
    let Some(code) = code else {
        print_error("devices pair", "missing <code>", None, &eff);
        return exit_code(EXIT_USAGE);
    };

    let (adb_path, adb_status) = resolve_adb_from_env(adb_override);
    let Some(path) = adb_path else {
        return emit_missing_adb("devices pair", &adb_status, &eff);
    };

    let prog = Program(path);
    match device::pair(&prog, address, code) {
        Ok(outcome) => {
            if eff.is_machine() {
                let val = serde_json::to_value(&outcome).unwrap_or(Value::Null);
                print_json_value(&val, &eff);
            } else {
                let (badge, tone) = if outcome.connected {
                    ("CONNECTED", Tone::Ok)
                } else if outcome.paired {
                    ("PAIRED", Tone::Info)
                } else {
                    ("FAILED", Tone::Err)
                };
                let blocks = vec![
                    Block::header_with_badge(
                        "Wireless ADB Pair",
                        Some(address.to_string()),
                        badge,
                        tone,
                    ),
                    Block::Fields(vec![
                        (
                            "Paired".to_string(),
                            if outcome.paired {
                                Cell::ok("yes")
                            } else {
                                Cell::err("no")
                            },
                        ),
                        (
                            "Connected".to_string(),
                            if outcome.connected {
                                Cell::ok("yes")
                            } else {
                                Cell::warn("no")
                            },
                        ),
                        ("Address".to_string(), opt_cell(outcome.address.as_deref())),
                        ("Message".to_string(), Cell::plain(&outcome.message)),
                    ]),
                ];
                print_blocks(&blocks, &eff);
            }
            exit_code(EXIT_OK)
        }
        Err(msg) => {
            if eff.is_machine() {
                print_json_value(
                    &json!({ "ok": false, "address": address, "error": msg }),
                    &eff,
                );
            } else {
                print_error("devices pair", &msg, None, &eff);
            }
            exit_code(EXIT_FAIL)
        }
    }
}

fn cmd_devices_connect(args: &[&str], out: &OutputContext) -> ExitCode {
    let mut address: Option<&str> = None;
    let mut adb_override: Option<&str> = None;
    let mut local_json = false;
    let mut i = 0;

    while i < args.len() {
        let arg = args[i];
        if arg == "--json" {
            local_json = true;
            i += 1;
        } else if arg == "--adb" {
            if i + 1 >= args.len() {
                print_error(
                    "devices connect",
                    "--adb requires <path>",
                    None,
                    &effective_out(out, local_json),
                );
                return exit_code(EXIT_USAGE);
            }
            adb_override = Some(args[i + 1]);
            i += 2;
        } else if arg.starts_with('-') || address.is_some() {
            print_error(
                "devices connect",
                &format!("unexpected argument {arg:?}"),
                None,
                &effective_out(out, local_json),
            );
            return exit_code(EXIT_USAGE);
        } else {
            address = Some(arg);
            i += 1;
        }
    }

    let eff = effective_out(out, local_json);
    let Some(address) = address else {
        print_error("devices connect", "missing <address>", None, &eff);
        return exit_code(EXIT_USAGE);
    };

    let (adb_path, adb_status) = resolve_adb_from_env(adb_override);
    let Some(path) = adb_path else {
        return emit_missing_adb("devices connect", &adb_status, &eff);
    };

    let prog = Program(path);
    match device::connect(&prog, address) {
        Ok(msg) => {
            if eff.is_machine() {
                print_json_value(
                    &json!({ "ok": true, "address": address, "message": msg }),
                    &eff,
                );
            } else {
                let blocks = vec![
                    Block::header_with_badge(
                        "Wireless ADB Connect",
                        Some(address.to_string()),
                        "CONNECTED",
                        Tone::Ok,
                    ),
                    Block::Fields(vec![
                        ("Address".to_string(), Cell::accent(address)),
                        ("Status".to_string(), Cell::ok("connected")),
                        ("Message".to_string(), Cell::plain(&msg)),
                    ]),
                ];
                print_blocks(&blocks, &eff);
            }
            exit_code(EXIT_OK)
        }
        Err(msg) => {
            if eff.is_machine() {
                print_json_value(
                    &json!({ "ok": false, "address": address, "error": msg }),
                    &eff,
                );
            } else {
                print_error("devices connect", &msg, None, &eff);
            }
            exit_code(EXIT_FAIL)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn specs_cover_all_dump_lab_and_device_commands() {
        let all = specs();
        assert_eq!(all.len(), 10);
        assert!(all.iter().all(|s| s.group == Group::Lab));
        assert!(all.iter().any(|s| s.path == ["lab", "pull-logs"]));
        assert!(all.iter().any(|s| s.path == ["dump", "inspect"]));
        assert!(all.iter().any(|s| s.path == ["devices", "adb-status"]));
        assert!(all.iter().any(|s| s.path == ["devices", "list"]));
        assert!(all.iter().any(|s| s.path == ["devices", "pair"]));
        assert!(all.iter().any(|s| s.path == ["devices", "connect"]));
    }

    #[test]
    fn dispatch_returns_none_for_unrelated_paths() {
        let ctx = AgentContext::default();
        let out = OutputContext::plain();
        assert!(dispatch(&["recomp", "doctor"], &[], &ctx, &out).is_none());
    }
}
