//! Kit, target export, verification, diff, delegation cert, and profile compile handlers.

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::process::ExitCode;

use mistel_core::agent::{call_tool, AgentContext};
use mistel_core::error::write_atomic;
use mistel_core::kit_cert::{
    inspect_kit_cert_bytes, inspect_kit_cert_file, issue_kit_cert, parse_pubkey_input,
    parse_revoked_input, parse_root_keys_map, read_secret_seed_file, CertificateInfo,
    DelegationRole, MAX_CERT_FILE,
};
use mistel_core::kit_controls::{
    add_controls, list_controls, remove_control, rename_control, set_default_control,
    ControlsReport,
};
use mistel_core::kit_export::{
    export_signed_peanuts_kit_with_cert, ExportOptions, KitExportReport,
};
use mistel_core::kit_verify::{
    load_trust_list_file, verify_kit_file_with_options, KitDiffReport, KitVerifyReport,
    VerifyOptions,
};
use mistel_core::kit_workflows::{
    derive_compat_features, load_fps_config, load_options_workflow, preview_fps_config,
    preview_options_workflow, save_fps_config, DerivedCompatFeatures, FpsWorkflowReport,
    OptionsWorkflowReport,
};
use mistel_core::profile_edit::{compile_runtime_profile, CompileProfileReport};
use mistel_core::targets::peanuts::PeanutsTarget;
use mistel_core::targets::{
    verify_artifact_with_options, TargetInfo, UniversalExportReport, UniversalVerifyReport,
};
use mistel_core::Seed;
use serde_json::{json, Value};

use crate::cli::{
    exit_code, ArgSpec, CommandSpec, FlagSpec, Group, Locality, EXIT_FAIL, EXIT_OK, EXIT_USAGE,
};
use crate::output::{
    print_blocks, print_error, print_json_value, Block, Cell, Column, OutputContext, OutputFormat,
    Tone,
};

const SPECS: &[CommandSpec] = &[
        CommandSpec {
            path: &["targets", "list"],
            aliases: &[],
            group: Group::Kit,
            summary: "List registered Mistel target adapters",
            description: "Lists available Mistel export and verification targets (peanuts, mnmf, mncf).",
            locality: Locality::Offline,
            args: &[],
            flags: &[FlagSpec::flag("json", "Emit JSON output")],
            examples: &["mistel targets list"],
        },
        CommandSpec {
            path: &["export"],
            aliases: &[&["export", "peanuts"]],
            group: Group::Kit,
            summary: "Export a Mistel project to a target archive (.pnk or .mnmf)",
            description: "Exports a validated Mistel project directory to `.pnk` (`export peanuts` or `--target peanuts`) or `.mnmf` (`--target mnmf`), with optional signing for peanuts kits.",
            locality: Locality::Offline,
            args: &[
                ArgSpec::optional("peanuts", "Optional legacy target subcommand (equivalent to --target peanuts)"),
                ArgSpec::required("project-dir", "Path to the Mistel project directory"),
            ],
            flags: &[
                FlagSpec::option("target", Some('t'), "peanuts|mnmf", "Target format to export"),
                FlagSpec::option("output", Some('o'), "out", "Destination archive path"),
                FlagSpec::repeatable("key", None, "key_file", "Signing secret key file (peanuts only)"),
                FlagSpec::option("cert", None, "kit.cert", "Delegation certificate file (requires --key)"),
                FlagSpec::flag("dry-run", "Build and verify archive in memory without writing to disk"),
                FlagSpec::flag("json", "Emit JSON output"),
            ],
            examples: &[
                "mistel export --target peanuts ./my-kit -o ./out.pnk",
                "mistel export --target mnmf ./my-kit -o ./out.mnmf",
                "mistel export peanuts ./my-kit -o ./out.pnk --dry-run",
            ],
        },
        CommandSpec {
            path: &["verify"],
            aliases: &[],
            group: Group::Kit,
            summary: "Verify any Mistel artifact (.pnk, .mnmf, or .mncf)",
            description: "Verifies archive integrity, schema, signatures, delegation certificates, and optional dump compatibility.",
            locality: Locality::Offline,
            args: &[ArgSpec::required("file", "Path to .pnk, .mnmf, or .mncf artifact")],
            flags: &[
                FlagSpec::option("dump", None, "dir", "Optional local Switch dump directory"),
                FlagSpec::option("trust", None, "file", "Optional mncf-keys/1 trust list or .pub key"),
                FlagSpec::option("root-key", None, "hex|file", "Optional trusted Ed25519 root key"),
                FlagSpec::option("revoked", None, "file", "Optional signed revocation list file"),
                FlagSpec::option("date", None, "YYYY-MM-DD", "Evaluation date for certificate validity"),
                FlagSpec::flag("json", "Emit JSON output"),
            ],
            examples: &["mistel verify ./out.pnk --dump ./dumps/0100000000ABC000"],
        },
        CommandSpec {
            path: &["verify-kit"],
            aliases: &[],
            group: Group::Kit,
            summary: "Verify a Peanuts Native Kit (.pnk) archive in detail",
            description: "Audits a `.pnk` container layout, `kit.toml` schema, capabilities, `patch-ops/1`, `compat.toml`, module SHA-256 digests, 3-tier trust, and dump build resolution.",
            locality: Locality::Offline,
            args: &[ArgSpec::required("file.pnk", "Path to the .pnk archive")],
            flags: &[
                FlagSpec::option("dump", None, "dir", "Optional local Switch dump directory"),
                FlagSpec::option("trust", None, "file", "Optional mncf-keys/1 trust list or .pub key"),
                FlagSpec::option("root-key", None, "hex|file", "Optional trusted Ed25519 root key"),
                FlagSpec::option("revoked", None, "file", "Optional signed revocation list file"),
                FlagSpec::option("date", None, "YYYY-MM-DD", "Evaluation date for certificate validity"),
                FlagSpec::flag("json", "Emit JSON output"),
            ],
            examples: &["mistel verify-kit ./out.pnk --trust ./trusted.toml"],
        },
        CommandSpec {
            path: &["diff-kit"],
            aliases: &[],
            group: Group::Kit,
            summary: "Compute module deltas and update impact between two .pnk archives",
            description: "Compares two `.pnk` archives and reports module changes and update impact (`none`, `meta`, `play`, `content`, `shaders`, `code`).",
            locality: Locality::Offline,
            args: &[
                ArgSpec::required("old.pnk", "Older .pnk archive path"),
                ArgSpec::required("new.pnk", "Newer .pnk archive path"),
            ],
            flags: &[FlagSpec::flag("json", "Emit JSON output")],
            examples: &["mistel diff-kit ./v1.pnk ./v2.pnk"],
        },
        CommandSpec {
            path: &["kit", "cert", "inspect"],
            aliases: &[&["cert", "inspect"]],
            group: Group::Kit,
            summary: "Inspect and verify a kit.cert delegation certificate",
            description: "Parses a `kit.cert` (`pnk-cert/1`) file and verifies root signature, revocations, and validity date window.",
            locality: Locality::Offline,
            args: &[ArgSpec::required("kit.cert", "Path to kit.cert file")],
            flags: &[
                FlagSpec::option("root-key", None, "hex|file", "Optional trusted Ed25519 root key"),
                FlagSpec::option("revoked", None, "file", "Optional signed revocation list file"),
                FlagSpec::option("date", None, "YYYY-MM-DD", "Evaluation date for validity window"),
                FlagSpec::flag("json", "Emit JSON output"),
            ],
            examples: &["mistel kit cert inspect ./kit.cert --root-key ./root.pub"],
        },
        CommandSpec {
            path: &["kit", "cert", "issue"],
            aliases: &[&["cert", "issue"]],
            group: Group::Kit,
            summary: "Issue a signed kit.cert delegation certificate",
            description: "Signs a delegated Ed25519 public key using a root secret key file and writes a `pnk-cert/1` certificate atomically.",
            locality: Locality::Offline,
            args: &[],
            flags: &[
                FlagSpec::option("root-key-file", None, "file", "Root Ed25519 secret key file"),
                FlagSpec::option("subject-pubkey", None, "hex|b64|pubfile", "Subject Ed25519 public key"),
                FlagSpec::option("role", None, "official_catalog|trusted_ci|maintainer", "Delegation role"),
                FlagSpec::option("scope", None, "tid[,tid...]", "Optional comma-separated Title ID scope"),
                FlagSpec::option("valid-from", None, "YYYY-MM-DD", "Optional validity start date"),
                FlagSpec::option("expires-at", None, "YYYY-MM-DD", "Optional expiration date"),
                FlagSpec::option("output", Some('o'), "kit.cert", "Destination certificate path"),
                FlagSpec::flag("json", "Emit JSON output"),
            ],
            examples: &[
                "mistel kit cert issue --root-key-file ./root.key --subject-pubkey ./ci.pub --role trusted_ci -o ./kit.cert",
            ],
        },
        CommandSpec {
            path: &["kit", "compile-profile"],
            aliases: &[&["compile-profile"]],
            group: Group::Kit,
            summary: "Compile profile/runtime.toml into a verified binary profile.bin",
            description: "Compiles `profile/runtime.toml` (`pnk-runtime/1`) into a CRC-verified `profile.bin` blob.",
            locality: Locality::Offline,
            args: &[ArgSpec::required("project-dir", "Path to the Mistel project directory")],
            flags: &[
                FlagSpec::option("output", Some('o'), "profile.bin", "Optional output file path for profile.bin"),
                FlagSpec::flag("json", "Emit JSON output"),
            ],
            examples: &["mistel kit compile-profile ./my-kit -o ./out/profile.bin"],
        },
        CommandSpec {
            path: &["kit", "controls", "add"],
            aliases: &[],
            group: Group::Kit,
            summary: "Add on-screen controller layouts from a Peanuts .pnc file",
            description: "Takes the layouts a `.pnc` exported in Peanuts holds for the project's game (its own and its named layouts, else the layout for all games) and the skin it uses into `ux/controls.pnc`. A taken name gets a number.",
            locality: Locality::Offline,
            args: &[
                ArgSpec::required("project-dir", "Path to the Mistel project directory"),
                ArgSpec::required("file.pnc", "Controller file exported in Peanuts"),
            ],
            flags: &[
                FlagSpec::option("name", None, "name", "Name for the layout when the file holds one"),
                FlagSpec::flag("json", "Emit JSON output"),
            ],
            examples: &["mistel kit controls add ./my-kit ./controls.pnc --name Racing"],
        },
        CommandSpec {
            path: &["kit", "controls", "list"],
            aliases: &[],
            group: Group::Kit,
            summary: "List the project's on-screen controller layouts",
            description: "Lists the layouts in `ux/controls.pnc`; the first is the game's default layout in the kit.",
            locality: Locality::Offline,
            args: &[ArgSpec::required("project-dir", "Path to the Mistel project directory")],
            flags: &[FlagSpec::flag("json", "Emit JSON output")],
            examples: &["mistel kit controls list ./my-kit"],
        },
        CommandSpec {
            path: &["kit", "controls", "rename"],
            aliases: &[],
            group: Group::Kit,
            summary: "Rename an on-screen controller layout",
            description: "Renames a layout in `ux/controls.pnc`; names are unique, case ignored, at most 40 characters.",
            locality: Locality::Offline,
            args: &[
                ArgSpec::required("project-dir", "Path to the Mistel project directory"),
                ArgSpec::required("name", "The layout's name"),
                ArgSpec::required("new-name", "Its new name"),
            ],
            flags: &[FlagSpec::flag("json", "Emit JSON output")],
            examples: &["mistel kit controls rename ./my-kit \"Racing 2\" Drift"],
        },
        CommandSpec {
            path: &["kit", "controls", "default"],
            aliases: &[],
            group: Group::Kit,
            summary: "Make an on-screen controller layout the game's default",
            description: "Moves a layout to the front of `ux/controls.pnc`: the kit gives it as the game's own layout, the others as its named layouts.",
            locality: Locality::Offline,
            args: &[
                ArgSpec::required("project-dir", "Path to the Mistel project directory"),
                ArgSpec::required("name", "The layout's name"),
            ],
            flags: &[FlagSpec::flag("json", "Emit JSON output")],
            examples: &["mistel kit controls default ./my-kit Drift"],
        },
        CommandSpec {
            path: &["kit", "controls", "remove"],
            aliases: &[],
            group: Group::Kit,
            summary: "Remove an on-screen controller layout",
            description: "Removes a layout from `ux/controls.pnc`; the file goes when no layout is left.",
            locality: Locality::Offline,
            args: &[
                ArgSpec::required("project-dir", "Path to the Mistel project directory"),
                ArgSpec::required("name", "The layout's name"),
            ],
            flags: &[FlagSpec::flag("json", "Emit JSON output")],
            examples: &["mistel kit controls remove ./my-kit Drift"],
        },
        CommandSpec {
            path: &["kit", "fps"],
            aliases: &[],
            group: Group::Kit,
            summary: "Inspect, preview, or update Custom FPS settings in profile/runtime.toml",
            description: "Reads [pacing] and [policies.host] FPS settings, optionally applies edits via round-trip-safe toml_edit when --apply is set, and checks profile/patches.toml.",
            locality: Locality::Offline,
            args: &[ArgSpec::required("project-dir", "Path to the Mistel project directory")],
            flags: &[
                FlagSpec::option("set-limit", None, "fps", "Set fps_limit"),
                FlagSpec::option("set-max", None, "fps", "Set fps_limit_max"),
                FlagSpec::option("set-min", None, "fps", "Set fps_limit_min"),
                FlagSpec::option("set-target", None, "fps", "Set fps_target"),
                FlagSpec::option("set-modes", None, "csv", "Set ascending fps_modes list (for example 30,60,120)"),
                FlagSpec::option("present-interval", None, "game|display", "Set present_interval"),
                FlagSpec::option("audio-clock", None, "frames|wall|hybrid", "Set policies.host.audio_clock"),
                FlagSpec::option("dump", None, "dir", "Optional local Switch dump directory"),
                FlagSpec::flag("apply", "Write validated changes atomically (dry-run preview otherwise)"),
                FlagSpec::flag("json", "Emit JSON output"),
            ],
            examples: &[
                "mistel kit fps ./my-kit --json",
                "mistel kit fps ./my-kit --set-limit 60 --set-max 120 --set-modes 30,60,120 --apply",
            ],
        },
        CommandSpec {
            path: &["kit", "options"],
            aliases: &[],
            group: Group::Kit,
            summary: "Inspect options, driver rules, display schema, and GPU rule matches",
            description: "Loads [[options]], [[driver_rules]], and GPU policies from profile/runtime.toml, validates display/screen.toml, and optionally evaluates rule matches for a GPU/driver.",
            locality: Locality::Offline,
            args: &[ArgSpec::required("project-dir", "Path to the Mistel project directory")],
            flags: &[
                FlagSpec::option("gpu", None, "name", "Target GPU name for rule match preview"),
                FlagSpec::option("driver", None, "name", "Target driver name for rule match preview"),
                FlagSpec::flag("json", "Emit JSON output"),
            ],
            examples: &[
                "mistel kit options ./my-kit --gpu \"Adreno (TM) 740\" --driver \"Turnip 25.0.0\"",
            ],
        },
        CommandSpec {
            path: &["kit", "compat-features"],
            aliases: &[],
            group: Group::Kit,
            summary: "Derive recommended CompatFeatures and audit compat.toml drift",
            description: "Computes implied CompatFeatures values from profile/runtime.toml, profile/patches.toml, and display/screen.toml and reports mismatches against compat.toml.",
            locality: Locality::Offline,
            args: &[ArgSpec::required("project-dir", "Path to the Mistel project directory")],
            flags: &[FlagSpec::flag("json", "Emit JSON output")],
            examples: &["mistel kit compat-features ./my-kit --json"],
        },
    ];

pub fn specs() -> Vec<CommandSpec> {
    SPECS.to_vec()
}

pub fn dispatch(
    path: &[&str],
    args: &[&str],
    ctx: &AgentContext,
    out: &OutputContext,
) -> Option<ExitCode> {
    match path {
        ["targets", "list"] => Some(handle_targets_list(args, ctx, out)),
        ["export", "peanuts"] => Some(handle_export_peanuts(args, ctx, out)),
        ["export"] => {
            if args.first().copied() == Some("peanuts") {
                Some(handle_export_peanuts(&args[1..], ctx, out))
            } else {
                Some(handle_export_target(args, ctx, out))
            }
        }
        ["verify"] => Some(handle_verify(args, ctx, out)),
        ["verify-kit"] => Some(handle_verify_kit(args, ctx, out)),
        ["diff-kit"] => Some(handle_diff_kit(args, ctx, out)),
        ["kit", "cert", "inspect"] | ["cert", "inspect"] => Some(handle_cert_inspect(args, out)),
        ["kit", "cert", "issue"] | ["cert", "issue"] => Some(handle_cert_issue(args, out)),
        ["kit", "compile-profile"] | ["compile-profile"] => Some(handle_compile_profile(args, out)),
        ["kit", "controls", action] => Some(handle_controls(action, args, out)),
        ["kit", "fps"] => Some(handle_fps(args, out)),
        ["kit", "options"] => Some(handle_options(args, out)),
        ["kit", "compat-features"] => Some(handle_compat_features(args, out)),
        _ => None,
    }
}

fn effective_out(out: &OutputContext, local_json: bool) -> OutputContext {
    if local_json && !out.is_machine() {
        let mut copy = *out;
        copy.format = OutputFormat::Json;
        copy.color = false;
        copy.stderr_color = false;
        copy
    } else {
        *out
    }
}

fn fail_usage(cmd: &str, msg: &str, hint: Option<&str>, out: &OutputContext) -> ExitCode {
    print_error(cmd, msg, hint, out);
    exit_code(EXIT_USAGE)
}

fn fail_runtime(cmd: &str, msg: &str, hint: Option<&str>, out: &OutputContext) -> ExitCode {
    print_error(cmd, msg, hint, out);
    exit_code(EXIT_FAIL)
}

struct VerifyCliArgs<'a> {
    file: &'a str,
    dump: Option<&'a str>,
    trust: Option<&'a str>,
    root_key: Option<&'a str>,
    revoked: Option<&'a str>,
    date: Option<&'a str>,
    local_json: bool,
}

fn parse_verify_args<'a>(
    rest: &[&'a str],
    cmd: &str,
    missing_msg: &str,
    out: &OutputContext,
) -> Result<VerifyCliArgs<'a>, ExitCode> {
    let mut file: Option<&'a str> = None;
    let mut dump: Option<&'a str> = None;
    let mut trust: Option<&'a str> = None;
    let mut root_key: Option<&'a str> = None;
    let mut revoked: Option<&'a str> = None;
    let mut date: Option<&'a str> = None;
    let mut local_json = false;
    let mut i = 0;

    while i < rest.len() {
        let arg = rest[i];
        if arg == "--json" {
            local_json = true;
            i += 1;
        } else if matches!(
            arg,
            "--dump" | "--trust" | "--root-key" | "--revoked" | "--date"
        ) {
            let Some(&val) = rest.get(i + 1) else {
                let placeholder = match arg {
                    "--dump" => "<dir>",
                    "--root-key" => "<hex|file>",
                    "--date" => "<YYYY-MM-DD>",
                    _ => "<file>",
                };
                return Err(fail_usage(
                    cmd,
                    &format!("{arg} requires {placeholder}"),
                    None,
                    out,
                ));
            };
            match arg {
                "--dump" => dump = Some(val),
                "--trust" => trust = Some(val),
                "--root-key" => root_key = Some(val),
                "--revoked" => revoked = Some(val),
                "--date" => date = Some(val),
                _ => {}
            }
            i += 2;
        } else if arg.starts_with('-') || file.is_some() {
            return Err(fail_usage(
                cmd,
                &format!("unexpected argument {arg:?}"),
                None,
                out,
            ));
        } else {
            file = Some(arg);
            i += 1;
        }
    }

    let eff = effective_out(out, local_json);
    let Some(file) = file else {
        return Err(fail_usage(cmd, missing_msg, None, &eff));
    };

    Ok(VerifyCliArgs {
        file,
        dump,
        trust,
        root_key,
        revoked,
        date,
        local_json,
    })
}

struct RootAndRevoked {
    root_keys: Option<HashMap<String, [u8; 32]>>,
    revoked_ids: Option<HashSet<String>>,
}

fn load_root_and_revoked(
    root_key: Option<&str>,
    revoked: Option<&str>,
) -> mistel_core::Result<RootAndRevoked> {
    let root_keys = root_key.map(parse_root_keys_map).transpose()?;
    let revoked_ids = revoked
        .map(|p| parse_revoked_input(Path::new(p), root_keys.as_ref()))
        .transpose()?;
    Ok(RootAndRevoked {
        root_keys,
        revoked_ids,
    })
}

fn read_signing_inputs(
    key_files: &[&str],
    cert_file: Option<&str>,
) -> mistel_core::Result<(Vec<Seed>, Option<Vec<u8>>)> {
    let mut seeds = Vec::with_capacity(key_files.len());
    for kf in key_files {
        seeds.push(read_secret_seed_file(Path::new(kf))?);
    }
    let cert_bytes = match cert_file {
        Some(p) => {
            let path = Path::new(p);
            let meta =
                std::fs::metadata(path).map_err(|e| mistel_core::error::io_error(path, &e))?;
            if meta.len() > MAX_CERT_FILE {
                return Err(mistel_core::Error::Value(format!(
                    "{} exceeds the {} byte maximum kit.cert size",
                    path.display(),
                    MAX_CERT_FILE
                )));
            }
            Some(mistel_core::error::read(path)?)
        }
        None => None,
    };
    Ok((seeds, cert_bytes))
}

fn handle_targets_list(args: &[&str], ctx: &AgentContext, out: &OutputContext) -> ExitCode {
    let mut local_json = false;
    for &arg in args {
        if arg == "--json" {
            local_json = true;
        } else {
            return fail_usage(
                "targets list",
                &format!("unexpected argument {arg:?}"),
                None,
                out,
            );
        }
    }
    let eff = effective_out(out, local_json);
    match call_tool(ctx, "targets.list", json!({})) {
        Ok(val) => {
            if eff.is_machine() {
                print_json_value(&val, &eff);
            } else if let Some(arr) = val.get("targets") {
                if let Ok(list) = serde_json::from_value::<Vec<TargetInfo>>(arr.clone()) {
                    render_targets_list(&list, &eff);
                }
            }
            exit_code(EXIT_OK)
        }
        Err(e) => fail_runtime("targets list", &e.to_string(), None, &eff),
    }
}

fn render_targets_list(targets: &[TargetInfo], out: &OutputContext) {
    let rows: Vec<Vec<Cell>> = targets
        .iter()
        .map(|t| {
            vec![
                Cell::accent(t.id.as_str()),
                Cell::plain(format!(".{}", t.extension)),
                Cell::info(t.domain.as_str()),
                if t.can_export {
                    Cell::ok("yes")
                } else {
                    Cell::muted("no")
                },
                if t.can_verify {
                    Cell::ok("yes")
                } else {
                    Cell::muted("no")
                },
                Cell::plain(t.description.as_str()),
            ]
        })
        .collect();

    print_blocks(
        &[
            Block::header("Registered Targets"),
            Block::Table {
                columns: vec![
                    Column::new("ID"),
                    Column::new("Ext"),
                    Column::new("Domain"),
                    Column::new("Export"),
                    Column::new("Verify"),
                    Column::new("Description").priority(1),
                ],
                rows,
                empty_message: Some("No targets registered.".to_string()),
            },
        ],
        out,
    );
}

fn handle_export_peanuts(args: &[&str], ctx: &AgentContext, out: &OutputContext) -> ExitCode {
    let mut project_dir: Option<&str> = None;
    let mut output_path: Option<&str> = None;
    let mut key_files: Vec<&str> = Vec::new();
    let mut cert_file: Option<&str> = None;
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
        } else if arg == "-o" || arg == "--output" {
            let Some(&val) = args.get(i + 1) else {
                return fail_usage(
                    "export peanuts",
                    &format!("{arg} requires <out.pnk>"),
                    None,
                    out,
                );
            };
            output_path = Some(val);
            i += 2;
        } else if arg == "--key" {
            let Some(&val) = args.get(i + 1) else {
                return fail_usage("export peanuts", "--key requires <key_file>", None, out);
            };
            key_files.push(val);
            i += 2;
        } else if arg == "--cert" {
            let Some(&val) = args.get(i + 1) else {
                return fail_usage("export peanuts", "--cert requires <kit.cert>", None, out);
            };
            cert_file = Some(val);
            i += 2;
        } else if arg.starts_with('-') || project_dir.is_some() {
            return fail_usage(
                "export peanuts",
                &format!("unexpected argument {arg:?}"),
                None,
                out,
            );
        } else {
            project_dir = Some(arg);
            i += 1;
        }
    }

    let eff = effective_out(out, local_json);
    let Some(project_dir) = project_dir else {
        return fail_usage("export peanuts", "missing <project-dir>", None, &eff);
    };
    let Some(output_path) = output_path else {
        return fail_usage("export peanuts", "missing -o <out.pnk>", None, &eff);
    };
    if cert_file.is_some() && key_files.is_empty() {
        return fail_usage(
            "export peanuts",
            "--cert requires --key <key_file>",
            None,
            &eff,
        );
    }

    if key_files.is_empty() {
        match call_tool(
            ctx,
            "kit.export",
            json!({
                "project_dir": project_dir,
                "output_path": output_path,
                "dry_run": dry_run
            }),
        ) {
            Ok(val) => {
                if eff.is_machine() {
                    print_json_value(&val, &eff);
                } else if let Ok(rep) = serde_json::from_value::<KitExportReport>(val) {
                    render_kit_export(&rep, &eff);
                }
                exit_code(EXIT_OK)
            }
            Err(e) => fail_runtime("export peanuts", &e.to_string(), None, &eff),
        }
    } else {
        let (seeds, cert_bytes) = match read_signing_inputs(&key_files, cert_file) {
            Ok(v) => v,
            Err(e) => return fail_runtime("export peanuts", &e.to_string(), None, &eff),
        };
        let raw_seeds: mistel_core::Zeroizing<Vec<[u8; 32]>> =
            mistel_core::Zeroizing::new(seeds.iter().map(|s| **s).collect());
        match export_signed_peanuts_kit_with_cert(
            Path::new(project_dir),
            Path::new(output_path),
            ExportOptions { dry_run },
            &raw_seeds,
            None,
            cert_bytes.as_deref(),
        ) {
            Ok(rep) => {
                if eff.is_machine() {
                    if let Ok(val) = serde_json::to_value(&rep) {
                        print_json_value(&val, &eff);
                    }
                } else {
                    render_kit_export(&rep, &eff);
                }
                exit_code(EXIT_OK)
            }
            Err(e) => fail_runtime("export peanuts", &e.to_string(), None, &eff),
        }
    }
}

fn handle_export_target(args: &[&str], ctx: &AgentContext, out: &OutputContext) -> ExitCode {
    let mut target: Option<&str> = None;
    let mut project_dir: Option<&str> = None;
    let mut output_path: Option<&str> = None;
    let mut key_files: Vec<&str> = Vec::new();
    let mut cert_file: Option<&str> = None;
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
            let Some(&val) = args.get(i + 1) else {
                return fail_usage("export", &format!("{arg} requires <target>"), None, out);
            };
            target = Some(val);
            i += 2;
        } else if arg == "-o" || arg == "--output" {
            let Some(&val) = args.get(i + 1) else {
                return fail_usage("export", &format!("{arg} requires <out>"), None, out);
            };
            output_path = Some(val);
            i += 2;
        } else if arg == "--key" {
            let Some(&val) = args.get(i + 1) else {
                return fail_usage("export", "--key requires <key_file>", None, out);
            };
            key_files.push(val);
            i += 2;
        } else if arg == "--cert" {
            let Some(&val) = args.get(i + 1) else {
                return fail_usage("export", "--cert requires <kit.cert>", None, out);
            };
            cert_file = Some(val);
            i += 2;
        } else if arg.starts_with('-') || project_dir.is_some() {
            return fail_usage("export", &format!("unexpected argument {arg:?}"), None, out);
        } else {
            project_dir = Some(arg);
            i += 1;
        }
    }

    let eff = effective_out(out, local_json);
    let Some(target) = target else {
        return fail_usage("export", "missing --target <peanuts|mnmf>", None, &eff);
    };
    let Some(project_dir) = project_dir else {
        return fail_usage("export", "missing <project-dir>", None, &eff);
    };
    let Some(output_path) = output_path else {
        return fail_usage("export", "missing -o <out>", None, &eff);
    };
    if cert_file.is_some() && key_files.is_empty() {
        return fail_usage("export", "--cert requires --key <key_file>", None, &eff);
    }

    if !key_files.is_empty() {
        if !target.trim().eq_ignore_ascii_case("peanuts") {
            return fail_usage(
                "export",
                "signed export with --key/--cert is only supported for target \"peanuts\"",
                None,
                &eff,
            );
        }
        let (seeds, cert_bytes) = match read_signing_inputs(&key_files, cert_file) {
            Ok(v) => v,
            Err(e) => return fail_runtime("export", &e.to_string(), None, &eff),
        };
        let raw_seeds: mistel_core::Zeroizing<Vec<[u8; 32]>> =
            mistel_core::Zeroizing::new(seeds.iter().map(|s| **s).collect());
        match PeanutsTarget::export_signed_with_cert(
            Path::new(project_dir),
            Path::new(output_path),
            dry_run,
            &raw_seeds,
            None,
            cert_bytes.as_deref(),
        ) {
            Ok(rep) => {
                if eff.is_machine() {
                    if let Ok(val) = serde_json::to_value(&rep) {
                        print_json_value(&val, &eff);
                    }
                } else {
                    render_universal_export(&rep, &eff);
                }
                exit_code(EXIT_OK)
            }
            Err(e) => fail_runtime("export", &e.to_string(), None, &eff),
        }
    } else {
        match call_tool(
            ctx,
            "project.export",
            json!({
                "target": target,
                "project_dir": project_dir,
                "output_path": output_path,
                "dry_run": dry_run
            }),
        ) {
            Ok(val) => {
                if eff.is_machine() {
                    print_json_value(&val, &eff);
                } else if let Ok(rep) = serde_json::from_value::<UniversalExportReport>(val) {
                    render_universal_export(&rep, &eff);
                }
                exit_code(EXIT_OK)
            }
            Err(e) => fail_runtime("export", &e.to_string(), None, &eff),
        }
    }
}

fn render_kit_export(rep: &KitExportReport, out: &OutputContext) {
    let badge_label = if rep.ok { "EXPORTED" } else { "FAILED" };
    let badge_tone = if rep.ok { Tone::Ok } else { Tone::Err };
    let fields = vec![
        ("Target".to_string(), Cell::accent(rep.target.as_str())),
        ("Project".to_string(), Cell::plain(rep.project_dir.as_str())),
        ("Output".to_string(), Cell::plain(rep.output_path.as_str())),
        (
            "Written".to_string(),
            if rep.written {
                Cell::ok("yes")
            } else {
                Cell::muted("no")
            },
        ),
        (
            "Dry Run".to_string(),
            Cell::plain(if rep.dry_run { "yes" } else { "no" }),
        ),
        (
            "Signed".to_string(),
            if rep.signed {
                Cell::ok("yes")
            } else {
                Cell::muted("no")
            },
        ),
        (
            "Archive".to_string(),
            Cell::plain(format!(
                "{} bytes, {} entries",
                rep.archive_bytes, rep.entry_count
            )),
        ),
    ];

    let mod_rows: Vec<Vec<Cell>> = rep
        .modules
        .iter()
        .map(|(name, d)| {
            vec![
                Cell::plain(name.as_str()),
                Cell::info(d.impact.as_str()),
                Cell::plain(d.file_count.to_string()),
                Cell::muted(d.sha256.as_str()),
            ]
        })
        .collect();

    let mut blocks = vec![
        Block::header_with_badge(
            "Kit Export",
            Some(rep.output_path.clone()),
            badge_label,
            badge_tone,
        ),
        Block::Fields(fields),
    ];
    if !mod_rows.is_empty() {
        blocks.push(Block::section("Modules"));
        blocks.push(Block::Table {
            columns: vec![
                Column::new("Module"),
                Column::new("Impact"),
                Column::new("Files").right(),
                Column::new("SHA-256").priority(1),
            ],
            rows: mod_rows,
            empty_message: None,
        });
    }
    print_blocks(&blocks, out);
}

fn render_universal_export(rep: &UniversalExportReport, out: &OutputContext) {
    let badge_label = if rep.ok { "EXPORTED" } else { "FAILED" };
    let badge_tone = if rep.ok { Tone::Ok } else { Tone::Err };
    let fields = vec![
        (
            "Target".to_string(),
            Cell::accent(format!("{} (.{})", rep.target_id, rep.extension)),
        ),
        (
            "Project Format".to_string(),
            Cell::info(rep.project_format.as_str()),
        ),
        ("Project".to_string(), Cell::plain(rep.project_dir.as_str())),
        ("Output".to_string(), Cell::plain(rep.output_path.as_str())),
        (
            "Written".to_string(),
            if rep.written {
                Cell::ok("yes")
            } else {
                Cell::muted("no")
            },
        ),
        (
            "Dry Run".to_string(),
            Cell::plain(if rep.dry_run { "yes" } else { "no" }),
        ),
        (
            "Signed".to_string(),
            if rep.signed {
                Cell::ok("yes")
            } else {
                Cell::muted("no")
            },
        ),
        (
            "Archive".to_string(),
            Cell::plain(format!(
                "{} bytes, {} entries",
                rep.archive_bytes, rep.entry_count
            )),
        ),
    ];

    print_blocks(
        &[
            Block::header_with_badge(
                "Target Export",
                Some(rep.output_path.clone()),
                badge_label,
                badge_tone,
            ),
            Block::Fields(fields),
        ],
        out,
    );
}

fn handle_verify(args: &[&str], ctx: &AgentContext, out: &OutputContext) -> ExitCode {
    let parsed = match parse_verify_args(args, "verify", "missing <file>", out) {
        Ok(v) => v,
        Err(code) => return code,
    };
    let eff = effective_out(out, parsed.local_json);

    let res = if parsed.root_key.is_some() || parsed.revoked.is_some() || parsed.date.is_some() {
        let trust = match parsed.trust {
            Some(p) => match load_trust_list_file(Path::new(p)) {
                Ok(t) => Some(t),
                Err(e) => return fail_runtime("verify", &e.to_string(), None, &eff),
            },
            None => None,
        };
        let trust_ctx = match load_root_and_revoked(parsed.root_key, parsed.revoked) {
            Ok(pair) => pair,
            Err(e) => return fail_runtime("verify", &e.to_string(), None, &eff),
        };
        let opts = VerifyOptions {
            dump_dir: parsed.dump.map(Path::new),
            trust: trust.as_ref(),
            root_keys: trust_ctx.root_keys.as_ref(),
            revoked_ids: trust_ctx.revoked_ids.as_ref(),
            at_date: parsed.date,
        };
        verify_artifact_with_options(Path::new(parsed.file), &opts).and_then(|r| {
            serde_json::to_value(r).map_err(|e| mistel_core::Error::Value(e.to_string()))
        })
    } else {
        let mut params = serde_json::Map::new();
        params.insert("path".to_string(), json!(parsed.file));
        if let Some(d) = parsed.dump {
            params.insert("dump".to_string(), json!(d));
        }
        if let Some(t) = parsed.trust {
            params.insert("trust".to_string(), json!(t));
        }
        call_tool(ctx, "artifact.verify", Value::Object(params))
            .map_err(|e| mistel_core::Error::Value(e.to_string()))
    };

    match res {
        Ok(val) => {
            let ok = val.get("ok").and_then(Value::as_bool).unwrap_or(false);
            if eff.is_machine() {
                print_json_value(&val, &eff);
            } else if let Ok(rep) = serde_json::from_value::<UniversalVerifyReport>(val) {
                render_universal_verify(&rep, &eff);
            }
            if ok {
                exit_code(EXIT_OK)
            } else {
                exit_code(EXIT_FAIL)
            }
        }
        Err(e) => fail_runtime("verify", &e.to_string(), None, &eff),
    }
}

fn render_universal_verify(rep: &UniversalVerifyReport, out: &OutputContext) {
    let badge_label = if rep.ok { "VERIFIED" } else { "FAILED" };
    let badge_tone = if rep.ok { Tone::Ok } else { Tone::Err };
    let identity_str = format!(
        "{} ({}) v{}",
        rep.identity.name.as_deref().unwrap_or("unnamed"),
        rep.identity.title_id.as_deref().unwrap_or("no-title-id"),
        rep.identity.version.as_deref().unwrap_or("unversioned")
    );
    let mut fields = vec![
        (
            "Artifact".to_string(),
            Cell::info(format!("{} (target={})", rep.artifact_kind, rep.target_id)),
        ),
        ("Identity".to_string(), Cell::plain(identity_str)),
        (
            "Trust Tier".to_string(),
            Cell::accent(rep.trust_tier.as_str()),
        ),
    ];
    if let Some(root_id) = rep.details["signature"]["delegatedByRoot"].as_str() {
        let role = rep.details["signature"]["delegationRole"]
            .as_str()
            .unwrap_or("unknown");
        fields.push((
            "Delegation".to_string(),
            Cell::plain(format!("root={root_id}, role={role}")),
        ));
    }

    let mut blocks = vec![
        Block::header_with_badge(
            "Artifact Verification",
            Some(rep.artifact_kind.clone()),
            badge_label,
            badge_tone,
        ),
        Block::Fields(fields),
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
    if !rep.errors.is_empty() {
        blocks.push(Block::List {
            title: Some("Errors".to_string()),
            items: rep.errors.iter().map(|s| Cell::err(s.as_str())).collect(),
        });
    }
    print_blocks(&blocks, out);
}

fn handle_verify_kit(args: &[&str], ctx: &AgentContext, out: &OutputContext) -> ExitCode {
    let parsed = match parse_verify_args(args, "verify-kit", "missing <file.pnk>", out) {
        Ok(v) => v,
        Err(code) => return code,
    };
    let eff = effective_out(out, parsed.local_json);

    let res = if parsed.root_key.is_some() || parsed.revoked.is_some() || parsed.date.is_some() {
        let trust = match parsed.trust {
            Some(p) => match load_trust_list_file(Path::new(p)) {
                Ok(t) => Some(t),
                Err(e) => return fail_runtime("verify-kit", &e.to_string(), None, &eff),
            },
            None => None,
        };
        let trust_ctx = match load_root_and_revoked(parsed.root_key, parsed.revoked) {
            Ok(pair) => pair,
            Err(e) => return fail_runtime("verify-kit", &e.to_string(), None, &eff),
        };
        let opts = VerifyOptions {
            dump_dir: parsed.dump.map(Path::new),
            trust: trust.as_ref(),
            root_keys: trust_ctx.root_keys.as_ref(),
            revoked_ids: trust_ctx.revoked_ids.as_ref(),
            at_date: parsed.date,
        };
        verify_kit_file_with_options(Path::new(parsed.file), &opts).and_then(|r| {
            serde_json::to_value(r).map_err(|e| mistel_core::Error::Value(e.to_string()))
        })
    } else {
        let mut params = serde_json::Map::new();
        params.insert("path".to_string(), json!(parsed.file));
        if let Some(d) = parsed.dump {
            params.insert("dump".to_string(), json!(d));
        }
        if let Some(t) = parsed.trust {
            params.insert("trust".to_string(), json!(t));
        }
        call_tool(ctx, "kit.verify", Value::Object(params))
            .map_err(|e| mistel_core::Error::Value(e.to_string()))
    };

    match res {
        Ok(val) => {
            let ok = val.get("ok").and_then(Value::as_bool).unwrap_or(false);
            if eff.is_machine() {
                print_json_value(&val, &eff);
            } else if let Ok(rep) = serde_json::from_value::<KitVerifyReport>(val) {
                render_kit_verify(&rep, &eff);
            }
            if ok {
                exit_code(EXIT_OK)
            } else {
                exit_code(EXIT_FAIL)
            }
        }
        Err(e) => fail_runtime("verify-kit", &e.to_string(), None, &eff),
    }
}

fn render_kit_verify(rep: &KitVerifyReport, out: &OutputContext) {
    let badge_label = if rep.ok { "VERIFIED" } else { "FAILED" };
    let badge_tone = if rep.ok { Tone::Ok } else { Tone::Err };
    let kit_str = format!(
        "{} ({}) v{}",
        rep.identity.name.as_deref().unwrap_or("unnamed"),
        rep.identity.title_id.as_deref().unwrap_or("no-title-id"),
        rep.identity.version.as_deref().unwrap_or("unversioned")
    );

    let mut fields = vec![
        ("Kit".to_string(), Cell::plain(kit_str)),
        (
            "Container".to_string(),
            Cell::plain(format!(
                "{} bytes, {} entries, offset0={}, stored={}",
                rep.container.archive_bytes,
                rep.container.entry_count,
                rep.container.kit_toml_offset_zero,
                rep.container.kit_toml_stored
            )),
        ),
        (
            "Trust".to_string(),
            Cell::accent(format!(
                "tier={}, signature={}",
                rep.trust_tier, rep.signature.status
            )),
        ),
    ];
    if let Some(ref root_id) = rep.signature.delegated_by_root {
        fields.push((
            "Delegation".to_string(),
            Cell::plain(format!(
                "root={root_id}, role={}",
                rep.signature
                    .delegation_role
                    .as_deref()
                    .unwrap_or("unknown")
            )),
        ));
    }
    if let Some(ref cert) = rep.signature.certificate {
        fields.push((
            "Certificate".to_string(),
            Cell::plain(format!(
                "role={}, delegated_key_id={}, root_trusted={:?}, revoked={}, date_valid={:?}",
                cert.role.as_deref().unwrap_or("unknown"),
                cert.delegated_key_id.as_deref().unwrap_or("none"),
                cert.root_trusted,
                cert.revoked,
                cert.date_valid
            )),
        ));
    }
    if rep.compat.present {
        fields.push((
            "Compat".to_string(),
            Cell::plain(format!(
                "status={}, confidence={}, reports={}, issues={}",
                rep.compat.status.as_deref().unwrap_or("unknown"),
                rep.compat.confidence.as_deref().unwrap_or("unknown"),
                rep.compat.device_report_count,
                rep.compat.known_issue_count
            )),
        ));
    }
    if !rep.abi.needs.is_empty() {
        fields.push((
            "ABI Needs".to_string(),
            Cell::plain(rep.abi.needs.join(", ")),
        ));
    }
    if rep.patches.runtime_arch == Some(32) {
        fields.push(("Runtime Arch".to_string(), Cell::plain("32-bit")));
    }
    if !rep.shader_artifacts.shader_edits.is_empty()
        || !rep.shader_artifacts.shader_edits_optional.is_empty()
        || !rep.shader_artifacts.shader_first.is_empty()
    {
        fields.push((
            "Shader Artifacts".to_string(),
            Cell::plain(format!(
                "edits={}, edits_optional={}, first={}",
                rep.shader_artifacts.shader_edits.len(),
                rep.shader_artifacts.shader_edits_optional.len(),
                rep.shader_artifacts.shader_first.len()
            )),
        ));
    }
    if rep.patches.present || rep.patches.content_recipe_count > 0 || rep.patches.has_screen_config
    {
        fields.push((
            "Patches".to_string(),
            Cell::plain(format!(
                "typed_ops={}, raw_cuts={}, anchors={}, content_recipes={}, screen_config={}",
                rep.patches.typed_op_count,
                rep.patches.raw_cut_count,
                rep.patches.anchor_count,
                rep.patches.content_recipe_count,
                rep.patches.has_screen_config
            )),
        ));
    }
    if let Some(ref dm) = rep.dump_match {
        fields.push((
            "Dump Match".to_string(),
            Cell::plain(format!(
                "title_matches={:?}, build_version={}",
                dm.title_id_matches,
                dm.matched_build_version.as_deref().unwrap_or("none")
            )),
        ));
    }
    if let Some(ref res) = rep.build_resolution {
        fields.push((
            "Build Resolution".to_string(),
            Cell::plain(format!(
                "version={}, match={}, status={}, shaders={} ({} files)",
                res.version.as_deref().unwrap_or("unlisted"),
                res.match_kind,
                res.status,
                res.shader_mode,
                res.shader_files.len()
            )),
        ));
    }

    let mod_rows: Vec<Vec<Cell>> = rep
        .modules
        .iter()
        .map(|m| {
            let st_cell = if m.status == "ok" {
                Cell::ok(m.status.as_str())
            } else {
                Cell::err(m.status.as_str())
            };
            vec![
                Cell::plain(m.name.as_str()),
                st_cell,
                Cell::plain(m.file_count.to_string()),
                Cell::muted(m.impact.as_deref().unwrap_or("-")),
            ]
        })
        .collect();

    let mut blocks = vec![
        Block::header_with_badge(
            "Kit Verification",
            rep.identity.id.clone(),
            badge_label,
            badge_tone,
        ),
        Block::Fields(fields),
    ];
    if !mod_rows.is_empty() {
        blocks.push(Block::section("Modules"));
        blocks.push(Block::Table {
            columns: vec![
                Column::new("Module"),
                Column::new("Status"),
                Column::new("Files").right(),
                Column::new("Impact").priority(1),
            ],
            rows: mod_rows,
            empty_message: None,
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
    if !rep.errors.is_empty() {
        blocks.push(Block::List {
            title: Some("Errors".to_string()),
            items: rep.errors.iter().map(|s| Cell::err(s.as_str())).collect(),
        });
    }
    print_blocks(&blocks, out);
}

fn handle_diff_kit(args: &[&str], ctx: &AgentContext, out: &OutputContext) -> ExitCode {
    let mut old_path: Option<&str> = None;
    let mut new_path: Option<&str> = None;
    let mut local_json = false;

    for &arg in args {
        if arg == "--json" {
            local_json = true;
        } else if arg.starts_with('-') {
            return fail_usage(
                "diff-kit",
                &format!("unexpected argument {arg:?}"),
                None,
                out,
            );
        } else if old_path.is_none() {
            old_path = Some(arg);
        } else if new_path.is_none() {
            new_path = Some(arg);
        } else {
            return fail_usage(
                "diff-kit",
                &format!("unexpected argument {arg:?}"),
                None,
                out,
            );
        }
    }

    let eff = effective_out(out, local_json);
    let (Some(old_path), Some(new_path)) = (old_path, new_path) else {
        return fail_usage("diff-kit", "expected <old.pnk> <new.pnk>", None, &eff);
    };

    match call_tool(
        ctx,
        "kit.diff",
        json!({ "old_path": old_path, "new_path": new_path }),
    ) {
        Ok(val) => {
            if eff.is_machine() {
                print_json_value(&val, &eff);
            } else if let Ok(rep) = serde_json::from_value::<KitDiffReport>(val) {
                render_diff_kit(&rep, &eff);
            }
            exit_code(EXIT_OK)
        }
        Err(e) => fail_runtime("diff-kit", &e.to_string(), None, &eff),
    }
}

fn render_diff_kit(rep: &KitDiffReport, out: &OutputContext) {
    let impact_tone = match rep.impact.as_str() {
        "none" | "meta" => Tone::Ok,
        "play" | "content" => Tone::Info,
        "shaders" => Tone::Warn,
        _ => Tone::Accent,
    };
    let fields = vec![
        (
            "Impact".to_string(),
            Cell::new(rep.impact.as_str(), impact_tone),
        ),
        (
            "Version".to_string(),
            Cell::plain(format!(
                "{} -> {} (changed={}, metadata_changed={})",
                rep.old_version, rep.new_version, rep.version_changed, rep.metadata_changed
            )),
        ),
        (
            "Game".to_string(),
            Cell::plain(format!(
                "{} -> {} (same_game={})",
                rep.old_title_id, rep.new_title_id, rep.same_game
            )),
        ),
    ];

    let rows: Vec<Vec<Cell>> = rep
        .changes
        .iter()
        .map(|ch| {
            vec![
                Cell::plain(ch.module.as_str()),
                Cell::info(ch.kind.as_str()),
                Cell::accent(ch.impact.as_str()),
                Cell::muted(ch.old_sha256.as_deref().unwrap_or("-")),
                Cell::muted(ch.new_sha256.as_deref().unwrap_or("-")),
            ]
        })
        .collect();

    print_blocks(
        &[
            Block::header_with_badge(
                "Kit Diff",
                Some(format!("{} -> {}", rep.old_id, rep.new_id)),
                rep.impact.as_str(),
                impact_tone,
            ),
            Block::Fields(fields),
            Block::section("Module Changes"),
            Block::Table {
                columns: vec![
                    Column::new("Module"),
                    Column::new("Kind"),
                    Column::new("Impact"),
                    Column::new("Old SHA-256").priority(2),
                    Column::new("New SHA-256").priority(2),
                ],
                rows,
                empty_message: Some("No module content changes.".to_string()),
            },
        ],
        out,
    );
}

fn handle_cert_inspect(args: &[&str], out: &OutputContext) -> ExitCode {
    let mut cert_path: Option<&str> = None;
    let mut root_key: Option<&str> = None;
    let mut revoked: Option<&str> = None;
    let mut date: Option<&str> = None;
    let mut local_json = false;
    let mut i = 0;

    while i < args.len() {
        let arg = args[i];
        if arg == "--json" {
            local_json = true;
            i += 1;
        } else if matches!(arg, "--root-key" | "--revoked" | "--date") {
            let Some(&val) = args.get(i + 1) else {
                return fail_usage(
                    "kit cert inspect",
                    &format!("{arg} requires a value"),
                    None,
                    out,
                );
            };
            match arg {
                "--root-key" => root_key = Some(val),
                "--revoked" => revoked = Some(val),
                "--date" => date = Some(val),
                _ => {}
            }
            i += 2;
        } else if arg.starts_with('-') || cert_path.is_some() {
            return fail_usage(
                "kit cert inspect",
                &format!("unexpected argument {arg:?}"),
                None,
                out,
            );
        } else {
            cert_path = Some(arg);
            i += 1;
        }
    }

    let eff = effective_out(out, local_json);
    let Some(cert_path) = cert_path else {
        return fail_usage("kit cert inspect", "missing <kit.cert>", None, &eff);
    };

    let trust_ctx = match load_root_and_revoked(root_key, revoked) {
        Ok(pair) => pair,
        Err(e) => return fail_runtime("kit cert inspect", &e.to_string(), None, &eff),
    };

    match inspect_kit_cert_file(
        Path::new(cert_path),
        trust_ctx.root_keys.as_ref(),
        trust_ctx.revoked_ids.as_ref(),
        date,
    ) {
        Ok(info) => {
            let ok = info.errors.is_empty() && !info.revoked;
            if eff.is_machine() {
                if let Ok(val) = serde_json::to_value(&info) {
                    print_json_value(&val, &eff);
                }
            } else {
                render_cert_info("Kit Certificate", Some(cert_path), &info, ok, &eff);
            }
            if ok {
                exit_code(EXIT_OK)
            } else {
                exit_code(EXIT_FAIL)
            }
        }
        Err(e) => fail_runtime("kit cert inspect", &e.to_string(), None, &eff),
    }
}

fn handle_cert_issue(args: &[&str], out: &OutputContext) -> ExitCode {
    let mut root_key_file: Option<&str> = None;
    let mut subject_pubkey: Option<&str> = None;
    let mut role_str: Option<&str> = None;
    let mut scope: Vec<String> = Vec::new();
    let mut valid_from: Option<&str> = None;
    let mut expires_at: Option<&str> = None;
    let mut output_path: Option<&str> = None;
    let mut local_json = false;
    let mut i = 0;

    while i < args.len() {
        let arg = args[i];
        if arg == "--json" {
            local_json = true;
            i += 1;
        } else if matches!(
            arg,
            "--root-key-file"
                | "--subject-pubkey"
                | "--role"
                | "--scope"
                | "--valid-from"
                | "--expires-at"
                | "-o"
                | "--output"
        ) {
            let Some(&val) = args.get(i + 1) else {
                return fail_usage(
                    "kit cert issue",
                    &format!("{arg} requires a value"),
                    None,
                    out,
                );
            };
            match arg {
                "--root-key-file" => root_key_file = Some(val),
                "--subject-pubkey" => subject_pubkey = Some(val),
                "--role" => role_str = Some(val),
                "--scope" => {
                    for part in val.split(',') {
                        let t = part.trim();
                        if !t.is_empty() {
                            scope.push(t.to_string());
                        }
                    }
                }
                "--valid-from" => valid_from = Some(val),
                "--expires-at" => expires_at = Some(val),
                "-o" | "--output" => output_path = Some(val),
                _ => {}
            }
            i += 2;
        } else {
            return fail_usage(
                "kit cert issue",
                &format!("unexpected argument {arg:?}"),
                None,
                out,
            );
        }
    }

    let eff = effective_out(out, local_json);
    let Some(root_key_file) = root_key_file else {
        return fail_usage(
            "kit cert issue",
            "missing --root-key-file <file>",
            None,
            &eff,
        );
    };
    let Some(subject_pubkey) = subject_pubkey else {
        return fail_usage(
            "kit cert issue",
            "missing --subject-pubkey <hex|b64|pubfile>",
            None,
            &eff,
        );
    };
    let Some(role_raw) = role_str else {
        return fail_usage(
            "kit cert issue",
            "missing --role <official_catalog|trusted_ci|maintainer>",
            None,
            &eff,
        );
    };
    let Some(role) = DelegationRole::parse(role_raw) else {
        return fail_usage(
            "kit cert issue",
            &format!("unknown role {role_raw:?}"),
            None,
            &eff,
        );
    };
    let Some(output_path) = output_path else {
        return fail_usage("kit cert issue", "missing -o <kit.cert>", None, &eff);
    };

    let run_issue = || -> mistel_core::Result<(CertificateInfo, usize)> {
        let root_seed = read_secret_seed_file(Path::new(root_key_file))?;
        let subject_pk = parse_pubkey_input(subject_pubkey)?;
        let cert_bytes =
            issue_kit_cert(&root_seed, subject_pk, role, scope, valid_from, expires_at)?;
        let out_p = Path::new(output_path);
        if let Some(parent) = out_p.parent().filter(|p| !p.as_os_str().is_empty()) {
            std::fs::create_dir_all(parent)
                .map_err(|e| mistel_core::error::io_error(parent, &e))?;
        }
        write_atomic(out_p, &cert_bytes)?;
        let info = inspect_kit_cert_bytes(&cert_bytes, None, None, None);
        Ok((info, cert_bytes.len()))
    };

    match run_issue() {
        Ok((info, byte_len)) => {
            if eff.is_machine() {
                print_json_value(
                    &json!({
                        "ok": true,
                        "outputPath": output_path,
                        "byteLen": byte_len,
                        "certificate": info,
                    }),
                    &eff,
                );
            } else {
                render_cert_info(
                    "Kit Certificate Issued",
                    Some(&format!("{output_path} ({byte_len} bytes)")),
                    &info,
                    true,
                    &eff,
                );
            }
            exit_code(EXIT_OK)
        }
        Err(e) => fail_runtime("kit cert issue", &e.to_string(), None, &eff),
    }
}

fn render_cert_info(
    title: &str,
    subtitle: Option<&str>,
    info: &CertificateInfo,
    ok: bool,
    out: &OutputContext,
) {
    let mut fields = vec![
        (
            "Present".to_string(),
            if info.present {
                Cell::ok("yes")
            } else {
                Cell::err("no")
            },
        ),
        (
            "Format".to_string(),
            Cell::info(info.format.as_deref().unwrap_or("unknown")),
        ),
        (
            "Delegated Key ID".to_string(),
            Cell::plain(info.delegated_key_id.as_deref().unwrap_or("none")),
        ),
        (
            "Role".to_string(),
            Cell::accent(info.role.as_deref().unwrap_or("none")),
        ),
        (
            "Signed By Root".to_string(),
            Cell::plain(info.signed_by_root_key_id.as_deref().unwrap_or("none")),
        ),
        (
            "Trust Check".to_string(),
            Cell::plain(format!(
                "root_trusted={:?}, revoked={}, date_valid={:?} (at {:?})",
                info.root_trusted, info.revoked, info.date_valid, info.valid_at_date
            )),
        ),
    ];
    if !info.scope_title_ids.is_empty() {
        fields.push((
            "Scope Title IDs".to_string(),
            Cell::plain(info.scope_title_ids.join(", ")),
        ));
    }
    if info.valid_from.is_some() || info.expires_at.is_some() {
        fields.push((
            "Validity".to_string(),
            Cell::plain(format!(
                "{} .. {}",
                info.valid_from.as_deref().unwrap_or("-"),
                info.expires_at.as_deref().unwrap_or("-")
            )),
        ));
    }

    let mut blocks = vec![
        Block::header_with_badge(
            title,
            subtitle.map(str::to_string),
            if ok { "VALID" } else { "INVALID" },
            if ok { Tone::Ok } else { Tone::Err },
        ),
        Block::Fields(fields),
    ];
    if !info.errors.is_empty() {
        blocks.push(Block::List {
            title: Some("Errors".to_string()),
            items: info.errors.iter().map(|s| Cell::err(s.as_str())).collect(),
        });
    }
    print_blocks(&blocks, out);
}

fn handle_compile_profile(args: &[&str], out: &OutputContext) -> ExitCode {
    let mut project_dir: Option<&str> = None;
    let mut output_path: Option<&str> = None;
    let mut local_json = false;
    let mut i = 0;

    while i < args.len() {
        let arg = args[i];
        if arg == "--json" {
            local_json = true;
            i += 1;
        } else if arg == "-o" || arg == "--output" {
            let Some(&val) = args.get(i + 1) else {
                return fail_usage(
                    "kit compile-profile",
                    &format!("{arg} requires <profile.bin>"),
                    None,
                    out,
                );
            };
            output_path = Some(val);
            i += 2;
        } else if arg.starts_with('-') || project_dir.is_some() {
            return fail_usage(
                "kit compile-profile",
                &format!("unexpected argument {arg:?}"),
                None,
                out,
            );
        } else {
            project_dir = Some(arg);
            i += 1;
        }
    }

    let eff = effective_out(out, local_json);
    let Some(project_dir) = project_dir else {
        return fail_usage("kit compile-profile", "missing <project-dir>", None, &eff);
    };

    match compile_runtime_profile(Path::new(project_dir), output_path.map(Path::new)) {
        Ok(rep) => {
            if eff.is_machine() {
                if let Ok(val) = serde_json::to_value(&rep) {
                    print_json_value(&val, &eff);
                }
            } else {
                render_compile_profile(&rep, &eff);
            }
            exit_code(EXIT_OK)
        }
        Err(e) => fail_runtime("kit compile-profile", &e.to_string(), None, &eff),
    }
}

fn render_compile_profile(rep: &CompileProfileReport, out: &OutputContext) {
    let fields = vec![
        (
            "Runtime".to_string(),
            Cell::plain(rep.runtime_path.as_str()),
        ),
        (
            "Output".to_string(),
            Cell::plain(rep.output_path.as_deref().unwrap_or("(preview only)")),
        ),
        (
            "Written".to_string(),
            if rep.written {
                Cell::ok("yes")
            } else {
                Cell::muted("no")
            },
        ),
        ("Bytes".to_string(), Cell::plain(rep.byte_len.to_string())),
        ("Magic".to_string(), Cell::info(rep.magic.as_str())),
        (
            "Format Version".to_string(),
            Cell::plain(rep.format_version.to_string()),
        ),
        ("SHA-256".to_string(), Cell::plain(rep.sha256.as_str())),
        (
            "Engine Family".to_string(),
            Cell::accent(rep.engine_family.as_str()),
        ),
        ("Mem Mode".to_string(), Cell::plain(rep.mem_mode.as_str())),
        (
            "Spin Budget (us)".to_string(),
            Cell::plain(rep.spin_budget_us.to_string()),
        ),
        (
            "Driver Overrides".to_string(),
            Cell::plain(rep.driver_override_count.to_string()),
        ),
        (
            "Legacy Env".to_string(),
            Cell::plain(rep.legacy_env_count.to_string()),
        ),
    ];
    print_blocks(
        &[
            Block::header_with_badge(
                "Compiled Runtime Profile",
                Some(rep.runtime_path.clone()),
                if rep.ok { "OK" } else { "FAIL" },
                if rep.ok { Tone::Ok } else { Tone::Err },
            ),
            Block::Fields(fields),
        ],
        out,
    );
}

fn handle_controls(action: &str, args: &[&str], out: &OutputContext) -> ExitCode {
    let cmd = format!("kit controls {action}");
    let wanted = match action {
        "list" => 1,
        "add" | "default" | "remove" => 2,
        _ => 3,
    };
    let mut pos: Vec<&str> = Vec::new();
    let mut name: Option<&str> = None;
    let mut local_json = false;
    let mut i = 0;
    while i < args.len() {
        let arg = args[i];
        if arg == "--json" {
            local_json = true;
            i += 1;
        } else if arg == "--name" && action == "add" {
            let Some(&val) = args.get(i + 1) else {
                return fail_usage(&cmd, "--name requires <name>", None, out);
            };
            name = Some(val);
            i += 2;
        } else if arg.starts_with('-') || pos.len() == wanted {
            return fail_usage(&cmd, &format!("unexpected argument {arg:?}"), None, out);
        } else {
            pos.push(arg);
            i += 1;
        }
    }
    let eff = effective_out(out, local_json);
    if pos.len() < wanted {
        return fail_usage(
            &cmd,
            "missing arguments",
            Some(&format!("mistel {cmd} --help")),
            &eff,
        );
    }
    let dir = Path::new(pos[0]);
    let res = match action {
        "add" => add_controls(dir, Path::new(pos[1]), name),
        "list" => list_controls(dir),
        "default" => set_default_control(dir, pos[1]),
        "remove" => remove_control(dir, pos[1]),
        _ => rename_control(dir, pos[1], pos[2]),
    };
    match res {
        Ok(rep) => {
            if eff.is_machine() {
                if let Ok(val) = serde_json::to_value(&rep) {
                    print_json_value(&val, &eff);
                }
            } else {
                render_controls(&rep, &eff);
            }
            exit_code(EXIT_OK)
        }
        Err(e) => fail_runtime(&cmd, &e.to_string(), None, &eff),
    }
}

fn render_controls(rep: &ControlsReport, out: &OutputContext) {
    let rows = rep
        .layouts
        .iter()
        .map(|l| {
            vec![
                Cell::accent(l.name.as_str()),
                if l.default {
                    Cell::ok("default")
                } else {
                    Cell::muted("named")
                },
                Cell::plain(l.screens.join(", ")),
                if rep.added.contains(&l.name) {
                    Cell::info("added")
                } else {
                    Cell::plain("")
                },
            ]
        })
        .collect();
    print_blocks(
        &[
            Block::header_with_badge(
                "Controller Layouts",
                Some(rep.title_id.clone()),
                rep.layouts.len().to_string(),
                Tone::Info,
            ),
            Block::Fields(vec![
                (
                    "File".to_string(),
                    Cell::plain(rep.file.as_deref().unwrap_or("(none)")),
                ),
                (
                    "Skin".to_string(),
                    Cell::plain(rep.skin.as_deref().unwrap_or("(none)")),
                ),
            ]),
            Block::Table {
                columns: vec![
                    Column::new("Name"),
                    Column::new("Role"),
                    Column::new("Screens").priority(1),
                    Column::new("").priority(2),
                ],
                rows,
                empty_message: Some(
                    "No controller layouts. Add one with `mistel kit controls add`.".to_string(),
                ),
            },
        ],
        out,
    );
}

fn parse_u16_flag(cmd: &str, flag: &str, raw: &str, out: &OutputContext) -> Result<u16, ExitCode> {
    raw.trim().parse::<u16>().map_err(|_| {
        fail_usage(
            cmd,
            &format!("{flag} requires a u16 integer, got {raw:?}"),
            None,
            out,
        )
    })
}

fn handle_fps(args: &[&str], out: &OutputContext) -> ExitCode {
    let cmd = "kit fps";
    let mut project_dir: Option<&str> = None;
    let mut set_limit: Option<&str> = None;
    let mut set_max: Option<&str> = None;
    let mut set_min: Option<&str> = None;
    let mut set_target: Option<&str> = None;
    let mut set_modes: Option<&str> = None;
    let mut present_interval: Option<&str> = None;
    let mut audio_clock: Option<&str> = None;
    let mut dump: Option<&str> = None;
    let mut apply = false;
    let mut local_json = false;
    let mut i = 0;

    while i < args.len() {
        let arg = args[i];
        if arg == "--json" {
            local_json = true;
            i += 1;
        } else if arg == "--apply" {
            apply = true;
            i += 1;
        } else if matches!(
            arg,
            "--set-limit"
                | "--set-max"
                | "--set-min"
                | "--set-target"
                | "--set-modes"
                | "--present-interval"
                | "--audio-clock"
                | "--dump"
        ) {
            let Some(&val) = args.get(i + 1) else {
                return fail_usage(cmd, &format!("{arg} requires a value"), None, out);
            };
            match arg {
                "--set-limit" => set_limit = Some(val),
                "--set-max" => set_max = Some(val),
                "--set-min" => set_min = Some(val),
                "--set-target" => set_target = Some(val),
                "--set-modes" => set_modes = Some(val),
                "--present-interval" => present_interval = Some(val),
                "--audio-clock" => audio_clock = Some(val),
                "--dump" => dump = Some(val),
                _ => {}
            }
            i += 2;
        } else if arg.starts_with('-') || project_dir.is_some() {
            return fail_usage(cmd, &format!("unexpected argument {arg:?}"), None, out);
        } else {
            project_dir = Some(arg);
            i += 1;
        }
    }

    let eff = effective_out(out, local_json);
    let Some(project_dir) = project_dir else {
        return fail_usage(cmd, "missing <project-dir>", None, &eff);
    };
    let pdir = Path::new(project_dir);
    let mut doc = match load_fps_config(pdir) {
        Ok(d) => d,
        Err(e) => return fail_runtime(cmd, &e.to_string(), None, &eff),
    };
    if let Some(v) = set_limit {
        match parse_u16_flag(cmd, "--set-limit", v, &eff) {
            Ok(n) => doc.fps_limit = n,
            Err(code) => return code,
        }
    }
    if let Some(v) = set_max {
        match parse_u16_flag(cmd, "--set-max", v, &eff) {
            Ok(n) => doc.fps_limit_max = n,
            Err(code) => return code,
        }
    }
    if let Some(v) = set_min {
        match parse_u16_flag(cmd, "--set-min", v, &eff) {
            Ok(n) => doc.fps_limit_min = n,
            Err(code) => return code,
        }
    }
    if let Some(v) = set_target {
        match parse_u16_flag(cmd, "--set-target", v, &eff) {
            Ok(n) => doc.fps_target = n,
            Err(code) => return code,
        }
    }
    if let Some(csv) = set_modes {
        let mut modes = Vec::new();
        for tok in csv.split(',').map(str::trim).filter(|s| !s.is_empty()) {
            match tok.parse::<u16>() {
                Ok(m) => modes.push(m),
                Err(_) => {
                    return fail_usage(
                        cmd,
                        &format!("invalid mode {tok:?} in --set-modes"),
                        None,
                        &eff,
                    );
                }
            }
        }
        doc.fps_modes = modes;
    }
    if let Some(pi) = present_interval {
        doc.present_interval = pi.to_string();
    }
    if let Some(ac) = audio_clock {
        doc.audio_clock = ac.to_string();
    }

    let dump_path = dump.map(Path::new);
    let res = if apply {
        save_fps_config(pdir, &doc, dump_path)
    } else {
        preview_fps_config(pdir, &doc, dump_path)
    };
    match res {
        Ok(rep) => {
            if eff.is_machine() {
                if let Ok(val) = serde_json::to_value(&rep) {
                    print_json_value(&val, &eff);
                }
            } else {
                render_fps_report(&rep, &eff);
            }
            exit_code(if rep.ok { EXIT_OK } else { EXIT_FAIL })
        }
        Err(e) => fail_runtime(cmd, &e.to_string(), None, &eff),
    }
}

fn render_fps_report(rep: &FpsWorkflowReport, out: &OutputContext) {
    let badge = if rep.ok {
        if rep.written {
            "SAVED"
        } else {
            "VALID"
        }
    } else {
        "INVALID"
    };
    let tone = if rep.ok { Tone::Ok } else { Tone::Err };
    let mut blocks = vec![
        Block::header_with_badge("FPS Workflow", None, badge, tone),
        Block::Fields(vec![
            (
                "Written".to_string(),
                Cell::plain(if rep.written { "yes" } else { "no (preview)" }),
            ),
            (
                "Errors".to_string(),
                Cell::plain(rep.errors.len().to_string()),
            ),
            (
                "Warnings".to_string(),
                Cell::plain(rep.warnings.len().to_string()),
            ),
        ]),
    ];
    if !rep.errors.is_empty() {
        blocks.push(Block::List {
            title: Some("Errors".to_string()),
            items: rep.errors.iter().map(|e| Cell::err(e.as_str())).collect(),
        });
    }
    if !rep.warnings.is_empty() {
        blocks.push(Block::List {
            title: Some("Warnings".to_string()),
            items: rep
                .warnings
                .iter()
                .map(|w| Cell::warn(w.as_str()))
                .collect(),
        });
    }
    print_blocks(&blocks, out);
}

fn handle_options(args: &[&str], out: &OutputContext) -> ExitCode {
    let cmd = "kit options";
    let mut project_dir: Option<&str> = None;
    let mut gpu: Option<&str> = None;
    let mut driver: Option<&str> = None;
    let mut local_json = false;
    let mut i = 0;

    while i < args.len() {
        let arg = args[i];
        if arg == "--json" {
            local_json = true;
            i += 1;
        } else if matches!(arg, "--gpu" | "--driver") {
            let Some(&val) = args.get(i + 1) else {
                return fail_usage(cmd, &format!("{arg} requires a value"), None, out);
            };
            if arg == "--gpu" {
                gpu = Some(val);
            } else {
                driver = Some(val);
            }
            i += 2;
        } else if arg.starts_with('-') || project_dir.is_some() {
            return fail_usage(cmd, &format!("unexpected argument {arg:?}"), None, out);
        } else {
            project_dir = Some(arg);
            i += 1;
        }
    }

    let eff = effective_out(out, local_json);
    let Some(project_dir) = project_dir else {
        return fail_usage(cmd, "missing <project-dir>", None, &eff);
    };
    let pdir = Path::new(project_dir);
    let doc = match load_options_workflow(pdir) {
        Ok(d) => d,
        Err(e) => return fail_runtime(cmd, &e.to_string(), None, &eff),
    };
    match preview_options_workflow(pdir, &doc, gpu, driver) {
        Ok(rep) => {
            if eff.is_machine() {
                if let Ok(val) = serde_json::to_value(&rep) {
                    print_json_value(&val, &eff);
                }
            } else {
                render_options_report(&rep, &eff);
            }
            exit_code(if rep.ok { EXIT_OK } else { EXIT_FAIL })
        }
        Err(e) => fail_runtime(cmd, &e.to_string(), None, &eff),
    }
}

fn render_options_report(rep: &OptionsWorkflowReport, out: &OutputContext) {
    let badge = if rep.ok { "VALID" } else { "INVALID" };
    let tone = if rep.ok { Tone::Ok } else { Tone::Err };
    let mut blocks = vec![
        Block::header_with_badge("Options Workflow", None, badge, tone),
        Block::Fields(vec![
            (
                "Display Schema".to_string(),
                if rep.display_schema_ok {
                    Cell::ok("ok")
                } else {
                    Cell::err("invalid")
                },
            ),
            (
                "GPU Group".to_string(),
                Cell::plain(rep.gpu_group.as_deref().unwrap_or("(none)")),
            ),
            (
                "Driver Kind".to_string(),
                Cell::plain(rep.driver_kind.as_deref().unwrap_or("(none)")),
            ),
            (
                "Rule Matches".to_string(),
                Cell::plain(
                    rep.rule_matches
                        .iter()
                        .filter(|m| m.matched)
                        .count()
                        .to_string(),
                ),
            ),
        ]),
    ];
    if !rep.errors.is_empty() {
        blocks.push(Block::List {
            title: Some("Errors".to_string()),
            items: rep.errors.iter().map(|e| Cell::err(e.as_str())).collect(),
        });
    }
    if !rep.warnings.is_empty() {
        blocks.push(Block::List {
            title: Some("Warnings".to_string()),
            items: rep
                .warnings
                .iter()
                .map(|w| Cell::warn(w.as_str()))
                .collect(),
        });
    }
    print_blocks(&blocks, out);
}

fn handle_compat_features(args: &[&str], out: &OutputContext) -> ExitCode {
    let cmd = "kit compat-features";
    let mut project_dir: Option<&str> = None;
    let mut local_json = false;

    for &arg in args {
        if arg == "--json" {
            local_json = true;
        } else if arg.starts_with('-') || project_dir.is_some() {
            return fail_usage(cmd, &format!("unexpected argument {arg:?}"), None, out);
        } else {
            project_dir = Some(arg);
        }
    }

    let eff = effective_out(out, local_json);
    let Some(project_dir) = project_dir else {
        return fail_usage(cmd, "missing <project-dir>", None, &eff);
    };
    match derive_compat_features(Path::new(project_dir)) {
        Ok(rep) => {
            if eff.is_machine() {
                if let Ok(val) = serde_json::to_value(&rep) {
                    print_json_value(&val, &eff);
                }
            } else {
                render_compat_features(&rep, &eff);
            }
            exit_code(EXIT_OK)
        }
        Err(e) => fail_runtime(cmd, &e.to_string(), None, &eff),
    }
}

fn render_compat_features(rep: &DerivedCompatFeatures, out: &OutputContext) {
    let rows = rep
        .derived
        .iter()
        .map(|(k, v)| {
            let cur = rep
                .current
                .get(k)
                .map(String::as_str)
                .unwrap_or("(missing)");
            vec![
                Cell::accent(k.as_str()),
                Cell::ok(v.as_str()),
                Cell::plain(cur),
            ]
        })
        .collect();
    let badge = if rep.mismatches.is_empty() {
        "ALIGNED"
    } else {
        "DRIFT"
    };
    let tone = if rep.mismatches.is_empty() {
        Tone::Ok
    } else {
        Tone::Warn
    };
    let mut blocks = vec![
        Block::header_with_badge("Compat Features", None, badge, tone),
        Block::Table {
            columns: vec![
                Column::new("Feature"),
                Column::new("Derived"),
                Column::new("compat.toml"),
            ],
            rows,
            empty_message: Some("No compat feature signals detected.".to_string()),
        },
    ];
    if !rep.mismatches.is_empty() {
        blocks.push(Block::List {
            title: Some("Mismatches".to_string()),
            items: rep
                .mismatches
                .iter()
                .map(|m| Cell::warn(m.as_str()))
                .collect(),
        });
    }
    print_blocks(&blocks, out);
}
