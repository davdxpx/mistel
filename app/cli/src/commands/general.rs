//! System commands: command catalog, shell completion, version metadata, and MCP spec.

use std::path::PathBuf;
use std::process::ExitCode;

use mistel_core::agent::AgentContext;
use mistel_runtime::updater::{
    default_update_key_candidates, load_update_signing_key, sign_release_dir,
};
use serde_json::{json, Value};

use crate::cli::{
    exit_code, generate_completion, ArgSpec, CommandSpec, FlagKind, FlagSpec, Group, Locality,
    EXIT_FAIL, EXIT_OK, EXIT_USAGE,
};
use crate::output::{
    print_blocks, print_error, print_json_value, Block, Cell, Column, OutputContext, OutputFormat,
    Tone,
};

const COMMANDS_FLAGS: &[FlagSpec] = &[FlagSpec::option(
    "group",
    Some('g'),
    "name",
    "Filter commands by group slug (project, kit, recomp, lab, content, cheats, keys, system)",
)];

const COMPLETION_ARGS: &[ArgSpec] = &[ArgSpec::required(
    "shell",
    "Target shell: bash, zsh, fish, or powershell",
)];

const UPDATE_SIGN_ARGS: &[ArgSpec] = &[ArgSpec::required(
    "dir",
    "Directory containing downloaded Mistel release installers",
)];

const UPDATE_SIGN_FLAGS: &[FlagSpec] = &[
    FlagSpec::option(
        "tag",
        Some('t'),
        "app-vX.Y.Z",
        "Release tag matching the downloaded installers",
    ),
    FlagSpec::option(
        "key",
        Some('k'),
        "path",
        "Path to the offline updater signing key (defaults to ~/.mistel/updater.key)",
    ),
    FlagSpec::option_default(
        "repo",
        None,
        "owner/name",
        "davdxpx/mistel",
        "GitHub repository slug for manifest download URLs",
    ),
    FlagSpec::option(
        "password-env",
        None,
        "VAR",
        "Read the updater key password from this environment variable",
    ),
];

pub fn specs() -> Vec<CommandSpec> {
    vec![
        CommandSpec {
            path: &["commands"],
            aliases: &[],
            group: Group::System,
            summary: "List all available CLI commands, groups, and flags",
            description: "Prints a structured table or machine-readable JSON catalog of all commands registered in mistel.",
            locality: Locality::Offline,
            args: &[],
            flags: COMMANDS_FLAGS,
            examples: &[
                "mistel commands",
                "mistel commands --group kit",
                "mistel commands --json",
            ],
        },
        CommandSpec {
            path: &["completion"],
            aliases: &[],
            group: Group::System,
            summary: "Generate a shell completion script from the command registry",
            description: "Outputs completion rules for bash, zsh, fish, or powershell.",
            locality: Locality::Offline,
            args: COMPLETION_ARGS,
            flags: &[],
            examples: &[
                "mistel completion bash",
                "mistel completion powershell",
            ],
        },
        CommandSpec {
            path: &["version"],
            aliases: &[],
            group: Group::System,
            summary: "Show mistel version and target platform metadata",
            description: "Prints the crate version, operating system, and CPU architecture.",
            locality: Locality::Offline,
            args: &[],
            flags: &[],
            examples: &["mistel version", "mistel version --json"],
        },
        CommandSpec {
            path: &["mcp"],
            aliases: &[],
            group: Group::System,
            summary: "Run the stdio JSON-RPC 2.0 Model Context Protocol (MCP) server",
            description: "Starts the line-delimited JSON-RPC 2.0 MCP server on stdin/stdout backed by mistel_core::agent.",
            locality: Locality::Offline,
            args: &[],
            flags: &[],
            examples: &["mistel mcp"],
        },
        CommandSpec {
            path: &["update", "sign"],
            aliases: &[&["release", "sign-update"]],
            group: Group::System,
            summary: "Sign downloaded release installers offline and generate latest.json",
            description: "Signs Mistel Windows/Linux installers in <dir> with the offline maintainer key, writes .sig files beside them, and generates latest.json without Node or external signing tools.",
            locality: Locality::Offline,
            args: UPDATE_SIGN_ARGS,
            flags: UPDATE_SIGN_FLAGS,
            examples: &[
                "mistel update sign ~/mistel-app-v0.3.0 --tag app-v0.3.0",
                "mistel update sign ./dist --tag app-v0.3.0 --key ~/.mistel/updater.key",
            ],
        },
    ]
}

pub fn dispatch(
    path: &[&str],
    args: &[&str],
    _ctx: &AgentContext,
    out: &OutputContext,
) -> Option<ExitCode> {
    match path {
        ["completion"] => Some(dispatch_completion(&specs(), args, out)),
        ["version"] => Some(dispatch_version(args, out)),
        ["update", "sign"] | ["release", "sign-update"] => Some(dispatch_update_sign(args, out)),
        _ => None,
    }
}

pub fn dispatch_commands(specs: &[CommandSpec], args: &[&str], out: &OutputContext) -> ExitCode {
    let mut group_raw: Option<&str> = None;
    let mut as_json = false;
    let mut i = 0;

    while i < args.len() {
        let arg = args[i];
        if arg == "--json" {
            as_json = true;
            i += 1;
        } else if let Some(val) = arg.strip_prefix("--group=") {
            group_raw = Some(val);
            i += 1;
        } else if arg == "--group" || arg == "-g" {
            if i + 1 >= args.len() {
                print_error("commands", &format!("{arg} requires <name>"), None, out);
                return exit_code(EXIT_USAGE);
            }
            group_raw = Some(args[i + 1]);
            i += 2;
        } else {
            print_error(
                "commands",
                &format!("unexpected argument {arg:?}"),
                None,
                out,
            );
            return exit_code(EXIT_USAGE);
        }
    }

    let filter = match group_raw {
        Some(raw) => match Group::from_slug(raw) {
            Some(g) => Some(g),
            None => {
                let valid: Vec<&str> = Group::ALL.iter().map(|g| g.slug()).collect();
                print_error(
                    "commands",
                    &format!("unknown group {raw:?}"),
                    Some(&format!("valid groups: {}", valid.join(", "))),
                    out,
                );
                return exit_code(EXIT_USAGE);
            }
        },
        None => None,
    };

    let matched: Vec<&CommandSpec> = specs
        .iter()
        .filter(|s| filter.is_none_or(|g| s.group == g))
        .collect();

    if out.is_machine() || as_json {
        let items: Vec<Value> = matched.iter().map(|s| spec_to_json(s)).collect();
        if out.format == OutputFormat::Ndjson {
            print_json_value(&Value::Array(items), out);
        } else {
            let val = json!({ "commands": items });
            print_json_value(&val, out);
        }
    } else {
        let subtitle = filter.map(|g| format!("Group: {} ({})", g.title(), g.slug()));
        let rows: Vec<Vec<Cell>> = matched
            .iter()
            .map(|s| {
                vec![
                    Cell::accent(s.primary_name()),
                    Cell::info(s.group.slug()),
                    Cell::muted(s.locality.label()),
                    Cell::plain(s.summary),
                ]
            })
            .collect();

        let blocks = vec![
            Block::header_with_badge(
                "Mistel CLI Commands",
                subtitle,
                format!("{} command(s)", matched.len()),
                Tone::Info,
            ),
            Block::Table {
                columns: vec![
                    Column::new("Command"),
                    Column::new("Group").priority(1),
                    Column::new("Locality").priority(2),
                    Column::new("Summary").priority(1),
                ],
                rows,
                empty_message: Some("No matching commands.".to_string()),
            },
            Block::hint("Run `mistel <command> --help` for full arguments and examples."),
        ];
        print_blocks(&blocks, out);
    }

    exit_code(EXIT_OK)
}

pub fn dispatch_completion(specs: &[CommandSpec], args: &[&str], out: &OutputContext) -> ExitCode {
    let mut shell: Option<&str> = None;
    let mut as_json = false;

    for &arg in args {
        if arg == "--json" {
            as_json = true;
        } else if arg.starts_with('-') || shell.is_some() {
            print_error(
                "completion",
                &format!("unexpected argument {arg:?}"),
                None,
                out,
            );
            return exit_code(EXIT_USAGE);
        } else {
            shell = Some(arg);
        }
    }

    let Some(shell) = shell else {
        print_error(
            "completion",
            "missing <shell> (expected bash, zsh, fish, or powershell)",
            None,
            out,
        );
        return exit_code(EXIT_USAGE);
    };

    match generate_completion(shell, specs) {
        Ok(script) => {
            if out.is_machine() || as_json {
                let val = json!({
                    "shell": shell.trim().to_ascii_lowercase(),
                    "script": script,
                });
                print_json_value(&val, out);
            } else {
                print!("{script}");
            }
            exit_code(EXIT_OK)
        }
        Err(e) => {
            print_error("completion", &e, None, out);
            exit_code(EXIT_USAGE)
        }
    }
}

fn dispatch_version(args: &[&str], out: &OutputContext) -> ExitCode {
    let mut as_json = false;
    for &arg in args {
        if arg == "--json" {
            as_json = true;
        } else {
            print_error(
                "version",
                &format!("unexpected argument {arg:?}"),
                None,
                out,
            );
            return exit_code(EXIT_USAGE);
        }
    }

    if as_json && !out.is_machine() {
        let json_out = OutputContext {
            format: OutputFormat::Json,
            ..*out
        };
        return run_version(&json_out);
    }
    run_version(out)
}

fn dispatch_update_sign(args: &[&str], out: &OutputContext) -> ExitCode {
    let mut dir: Option<PathBuf> = None;
    let mut tag: Option<String> = None;
    let mut key_path: Option<PathBuf> = None;
    let mut repo = "davdxpx/mistel".to_string();
    let mut password_env = "MISTEL_UPDATE_KEY_PASSWORD".to_string();
    let mut as_json = false;

    let mut i = 0;
    while i < args.len() {
        match args[i] {
            "--json" => as_json = true,
            "-t" | "--tag" => {
                i += 1;
                if i >= args.len() {
                    print_error("update sign", "missing value for --tag", None, out);
                    return exit_code(EXIT_USAGE);
                }
                tag = Some(args[i].to_string());
            }
            "-k" | "--key" => {
                i += 1;
                if i >= args.len() {
                    print_error("update sign", "missing value for --key", None, out);
                    return exit_code(EXIT_USAGE);
                }
                key_path = Some(PathBuf::from(args[i]));
            }
            "--repo" => {
                i += 1;
                if i >= args.len() {
                    print_error("update sign", "missing value for --repo", None, out);
                    return exit_code(EXIT_USAGE);
                }
                repo = args[i].to_string();
            }
            "--password-env" => {
                i += 1;
                if i >= args.len() {
                    print_error("update sign", "missing value for --password-env", None, out);
                    return exit_code(EXIT_USAGE);
                }
                password_env = args[i].to_string();
            }
            arg if arg.starts_with('-') => {
                print_error("update sign", &format!("unknown flag {arg:?}"), None, out);
                return exit_code(EXIT_USAGE);
            }
            arg => {
                if dir.is_some() {
                    print_error(
                        "update sign",
                        &format!("unexpected argument {arg:?}"),
                        None,
                        out,
                    );
                    return exit_code(EXIT_USAGE);
                }
                dir = Some(PathBuf::from(arg));
            }
        }
        i += 1;
    }

    let Some(dir) = dir else {
        print_error(
            "update sign",
            "missing <dir> containing downloaded installers",
            None,
            out,
        );
        return exit_code(EXIT_USAGE);
    };
    let Some(tag) = tag else {
        print_error(
            "update sign",
            "missing required --tag app-vX.Y.Z",
            None,
            out,
        );
        return exit_code(EXIT_USAGE);
    };

    let resolved_key = if let Some(explicit) = key_path {
        explicit
    } else {
        let candidates = default_update_key_candidates();
        let Some(found) = candidates.iter().find(|p| p.is_file()).cloned() else {
            let searched = candidates
                .iter()
                .map(|p| p.display().to_string())
                .collect::<Vec<_>>()
                .join(", ");
            print_error(
                "update sign",
                &format!("no updater signing key found (checked: {searched})"),
                Some("Pass --key <path> or store your key at ~/.mistel/updater.key."),
                out,
            );
            return exit_code(EXIT_FAIL);
        };
        found
    };

    let raw_key = match std::fs::read_to_string(&resolved_key) {
        Ok(s) => s,
        Err(e) => {
            print_error(
                "update sign",
                &format!("could not read {}: {e}", resolved_key.display()),
                None,
                out,
            );
            return exit_code(EXIT_FAIL);
        }
    };

    let password = if let Ok(pw) = std::env::var(&password_env) {
        Some(pw)
    } else {
        match rpassword::prompt_password("Updater key password: ") {
            Ok(pw) => Some(pw),
            Err(e) => {
                print_error(
                    "update sign",
                    &format!("could not read key password: {e}"),
                    Some("Set MISTEL_UPDATE_KEY_PASSWORD or pass --password-env <VAR>."),
                    out,
                );
                return exit_code(EXIT_FAIL);
            }
        }
    };

    let signing_key = match load_update_signing_key(&raw_key, password) {
        Ok(k) => k,
        Err(e) => {
            print_error("update sign", &e, None, out);
            return exit_code(EXIT_FAIL);
        }
    };

    match sign_release_dir(&dir, &tag, &repo, &signing_key) {
        Ok(summary) => {
            if out.is_machine() || as_json {
                let target_out = if out.is_machine() {
                    *out
                } else {
                    OutputContext {
                        format: OutputFormat::Json,
                        ..*out
                    }
                };
                print_json_value(&json!(summary), &target_out);
            } else {
                let rows: Vec<Vec<Cell>> = summary
                    .signed_files
                    .iter()
                    .map(|name| vec![Cell::accent(name), Cell::ok(format!("{name}.sig"))])
                    .collect();
                let blocks = vec![
                    Block::header_with_badge(
                        "Signed Release Installers",
                        Some(summary.manifest_path.display().to_string()),
                        summary.tag,
                        Tone::Ok,
                    ),
                    Block::Table {
                        columns: vec![
                            Column::new("Installer"),
                            Column::new("Signature File").priority(1),
                        ],
                        rows,
                        empty_message: None,
                    },
                    Block::Fields(vec![(
                        "Platforms".to_string(),
                        Cell::plain(summary.platforms.join(", ")),
                    )]),
                ];
                print_blocks(&blocks, out);
            }
            exit_code(EXIT_OK)
        }
        Err(e) => {
            print_error("update sign", &e, None, out);
            exit_code(EXIT_FAIL)
        }
    }
}

pub fn run_version(out: &OutputContext) -> ExitCode {
    let name = option_env!("CARGO_BIN_NAME").unwrap_or("mistel");
    let version = env!("CARGO_PKG_VERSION");
    let os = std::env::consts::OS;
    let arch = std::env::consts::ARCH;

    if out.is_machine() {
        let val = json!({
            "name": name,
            "version": version,
            "os": os,
            "arch": arch,
        });
        print_json_value(&val, out);
    } else {
        let blocks = vec![
            Block::header_with_badge(
                name,
                Some("Command-line workbench & local MCP server for Mistel".to_string()),
                format!("v{version}"),
                Tone::Ok,
            ),
            Block::Fields(vec![
                ("Version".to_string(), Cell::plain(version)),
                ("Target".to_string(), Cell::plain(format!("{os}/{arch}"))),
            ]),
        ];
        print_blocks(&blocks, out);
    }

    exit_code(EXIT_OK)
}

fn spec_to_json(spec: &CommandSpec) -> Value {
    let aliases: Vec<String> = spec.aliases.iter().map(|a| a.join(" ")).collect();
    let args: Vec<Value> = spec
        .args
        .iter()
        .map(|a| {
            json!({
                "name": a.name,
                "required": a.required,
                "variadic": a.variadic,
                "description": a.description,
            })
        })
        .collect();
    let flags: Vec<Value> = spec
        .flags
        .iter()
        .map(|f| {
            let (kind, placeholder) = match f.kind {
                FlagKind::Bool => ("bool", None),
                FlagKind::String(ph) => ("string", Some(ph)),
                FlagKind::Repeatable(ph) => ("repeatable", Some(ph)),
            };
            json!({
                "long": f.long,
                "short": f.short.map(|c| c.to_string()),
                "kind": kind,
                "placeholder": placeholder,
                "default": f.default,
                "description": f.description,
            })
        })
        .collect();

    json!({
        "command": spec.primary_name(),
        "path": spec.path,
        "aliases": aliases,
        "group": spec.group.slug(),
        "groupTitle": spec.group.title(),
        "locality": spec.locality.label(),
        "summary": spec.summary,
        "description": spec.description,
        "args": args,
        "flags": flags,
        "examples": spec.examples,
    })
}
