//! Cheat library scanning, .mncf validation, conversion, and porting CLI commands.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use mistel_core::agent::{call_tool, AgentContext};
use mistel_core::error::write_atomic;
use mistel_core::library::{Index, Library};
use mistel_core::Cancel;
use mistel_runtime::convert::{self as rt_convert, Job, JobSource, Kind};
use mistel_runtime::port::{
    self as rt_port, PortView, RunRequest, Source as PortSource, WriteRequest, Written,
};
use mistel_runtime::settings;
use mncf::convert::{self as mncf_convert, ATMOSPHERE_LIMITS};
use serde_json::{json, Value};

use crate::cli::{
    exit_code, resolve_app_paths, ArgSpec, CommandSpec, FlagSpec, Group, Locality, EXIT_FAIL,
    EXIT_OK, EXIT_USAGE,
};
use crate::output::{
    print_blocks, print_error, print_json_value, Block, Cell, Column, OutputContext, Tone,
};

const CHECK_ARGS: &[ArgSpec] = &[ArgSpec::required("file.mncf", "Path to .mncf cheat file")];

const LIBRARY_SCAN_ARGS: &[ArgSpec] = &[ArgSpec::variadic_optional(
    "folder",
    "Folders to scan for .mncf and .mncp files (defaults to configured library folders)",
)];

const LIBRARY_SCAN_FLAGS: &[FlagSpec] = &[FlagSpec::repeatable(
    "dump",
    None,
    "dir",
    "Dump folder containing exefs/main NSOs for fit verification (repeatable)",
)];

const CHEATS_CONVERT_ARGS: &[ArgSpec] = &[ArgSpec::required(
    "input",
    "Input cheat file, folder, ZIP, or .mncf file",
)];

const CHEATS_CONVERT_FLAGS: &[FlagSpec] = &[
    FlagSpec::option(
        "output",
        Some('o'),
        "output",
        "Output .mncf file, .txt file, or directory",
    ),
    FlagSpec::option(
        "to",
        None,
        "mncf|atmosphere",
        "Target format (inferred from extension if omitted)",
    ),
    FlagSpec::option(
        "author",
        None,
        "name",
        "Author credit when converting to .mncf",
    ),
    FlagSpec::option(
        "title-id",
        None,
        "TID",
        "16-hex-digit Switch title ID when not present in input path",
    ),
    FlagSpec::option(
        "build-id",
        None,
        "BID",
        "Build ID (or build key) to target or assign",
    ),
];

const CHEATS_PORT_ARGS: &[ArgSpec] = &[ArgSpec::required("mncf", "Input .mncf cheat file")];

const CHEATS_PORT_FLAGS: &[FlagSpec] = &[
    FlagSpec::option(
        "old",
        None,
        "exefs-or-main",
        "Old build main NSO file or dump/exefs directory",
    ),
    FlagSpec::option(
        "new",
        None,
        "exefs-or-main",
        "New build main NSO file or dump/exefs directory",
    ),
    FlagSpec::option(
        "output",
        Some('o'),
        "out.mncf",
        "Output path for the ported .mncf file",
    ),
    FlagSpec::option(
        "from",
        None,
        "build-key",
        "Source build key inside the .mncf file",
    ),
    FlagSpec::option(
        "version",
        None,
        "ver",
        "Display version name for the new build (for example 1.1.0)",
    ),
    FlagSpec::flag("replace", "Overwrite output file if it already exists"),
];

pub fn specs() -> Vec<CommandSpec> {
    vec![
        CommandSpec {
            path: &["check"],
            aliases: &[&["cheats", "check"]],
            group: Group::Cheats,
            summary: "Validate an .mncf cheat file against the specification",
            description: "Checks syntax, signatures, build definitions, and cheat rules for a local .mncf file.",
            locality: Locality::Offline,
            args: CHECK_ARGS,
            flags: &[],
            examples: &[
                "mistel-cli check ./cheats/0100000000ABC000.mncf",
                "mistel-cli cheats check ./cheats/0100000000ABC000.mncf --json",
            ],
        },
        CommandSpec {
            path: &["library", "scan"],
            aliases: &[],
            group: Group::Cheats,
            summary: "Scan cheat and dump folders into a game/version fit index",
            description: "Scans the given folders (or configured library folders from settings.json) for .mncf files, .mncp packs, and game dumps.",
            locality: Locality::Offline,
            args: LIBRARY_SCAN_ARGS,
            flags: LIBRARY_SCAN_FLAGS,
            examples: &[
                "mistel-cli library scan",
                "mistel-cli library scan ./cheats --dump ./dumps --json",
            ],
        },
        CommandSpec {
            path: &["cheats", "convert"],
            aliases: &[],
            group: Group::Cheats,
            summary: "Convert cheats between Atmosphere/patch formats and .mncf",
            description: "Converts Atmosphere .txt, IPS/IPS32/pchtxt, folders, or ZIP archives to .mncf, or exports .mncf builds back to Atmosphere .txt.",
            locality: Locality::Offline,
            args: CHEATS_CONVERT_ARGS,
            flags: CHEATS_CONVERT_FLAGS,
            examples: &[
                "mistel-cli cheats convert ./0123456789ABCDEF.txt -o ./out.mncf --title-id 0100000000ABC000",
                "mistel-cli cheats convert ./out.mncf -o ./0123456789ABCDEF.txt --to atmosphere",
            ],
        },
        CommandSpec {
            path: &["cheats", "port"],
            aliases: &[],
            group: Group::Cheats,
            summary: "Port an .mncf cheat file from an old main NSO to a new build",
            description: "Matches code patterns, instructions, and data references between two main NSO binaries and writes a new .mncf file with ported offsets.",
            locality: Locality::Offline,
            args: CHEATS_PORT_ARGS,
            flags: CHEATS_PORT_FLAGS,
            examples: &[
                "mistel-cli cheats port ./game.mncf --old ./dumps/1.0.0/exefs --new ./dumps/1.1.0/exefs -o ./game-1.1.0.mncf",
            ],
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
        ["check"] | ["cheats", "check"] => Some(run_check(args, ctx, out)),
        ["library", "scan"] => Some(run_library_scan(args, out)),
        ["cheats", "convert"] => Some(run_cheats_convert(args, out)),
        ["cheats", "port"] => Some(run_cheats_port(args, out)),
        _ => None,
    }
}

fn require_next<'a>(
    cmd: &str,
    flag: &str,
    need: &str,
    rest: &'a [&'a str],
    idx: &mut usize,
    out: &OutputContext,
) -> Result<&'a str, ExitCode> {
    if *idx + 1 >= rest.len() {
        print_error(cmd, &format!("{flag} requires {need}"), None, out);
        return Err(exit_code(EXIT_USAGE));
    }
    let val = rest[*idx + 1];
    *idx += 2;
    Ok(val)
}

fn is_hex16(s: &str) -> bool {
    s.len() == 16 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

fn run_check(args: &[&str], ctx: &AgentContext, out: &OutputContext) -> ExitCode {
    let mut file: Option<&str> = None;
    let mut as_json = false;
    for &arg in args {
        if arg == "--json" {
            as_json = true;
        } else if arg.starts_with('-') || file.is_some() {
            print_error("check", &format!("unexpected argument {arg:?}"), None, out);
            return exit_code(EXIT_USAGE);
        } else {
            file = Some(arg);
        }
    }
    let Some(file) = file else {
        print_error("check", "missing <file.mncf>", None, out);
        return exit_code(EXIT_USAGE);
    };

    match call_tool(ctx, "check.file", json!({ "path": file })) {
        Ok(val) => {
            let ok = val.get("ok").and_then(Value::as_bool).unwrap_or(false);
            if out.is_machine() || as_json {
                print_json_value(&val, out);
            } else {
                render_check(file, ok, &val, out);
            }
            if ok {
                exit_code(EXIT_OK)
            } else {
                exit_code(EXIT_FAIL)
            }
        }
        Err(e) => {
            print_error("check", &e.to_string(), None, out);
            exit_code(EXIT_FAIL)
        }
    }
}

fn render_check(file: &str, ok: bool, val: &Value, out: &OutputContext) {
    let badge = if ok { "pass" } else { "fail" };
    let tone = if ok { Tone::Ok } else { Tone::Err };
    let mut blocks = vec![Block::header_with_badge(
        "MNCF Check",
        Some(file.to_string()),
        badge,
        tone,
    )];

    let mut fields = vec![("File".to_string(), Cell::plain(file.to_string()))];
    if let Ok(bytes) = std::fs::read(file) {
        if let Ok(parsed) = mncf::load(&bytes, None) {
            let game_label = match &parsed.game_name {
                Some(gn) if !gn.is_empty() => format!("{gn} ({})", parsed.game_id),
                _ => parsed.game_id.clone(),
            };
            let valid_cheats = parsed.cheats.iter().filter(|c| c.problem.is_none()).count();
            let builds_label = if parsed.builds.is_empty() {
                "0".to_string()
            } else {
                let keys: Vec<&str> = parsed.builds.iter().map(|b| b.version.as_str()).collect();
                format!("{} ({})", parsed.builds.len(), keys.join(", "))
            };
            fields.push(("Name".to_string(), Cell::accent(parsed.name.clone())));
            fields.push(("Game".to_string(), Cell::plain(game_label)));
            fields.push(("Builds".to_string(), Cell::info(builds_label)));
            fields.push((
                "Cheats".to_string(),
                Cell::plain(format!(
                    "{} total ({valid_cheats} valid)",
                    parsed.cheats.len()
                )),
            ));
            fields.push((
                "Signature".to_string(),
                Cell::plain(parsed.signature.result.clone()),
            ));
        }
    }
    blocks.push(Block::Fields(fields));

    if let Some(lines) = val.get("lines").and_then(Value::as_array) {
        let items: Vec<Cell> = lines
            .iter()
            .filter_map(Value::as_str)
            .map(|line| {
                if line.starts_with("fail ") || line.starts_with("error ") {
                    Cell::err(line.to_string())
                } else if line.starts_with("warning ") {
                    Cell::warn(line.to_string())
                } else {
                    Cell::plain(line.to_string())
                }
            })
            .collect();
        if !items.is_empty() {
            blocks.push(Block::List {
                title: Some("Checks".to_string()),
                items,
            });
        }
    }

    print_blocks(&blocks, out);
}

fn run_library_scan(args: &[&str], out: &OutputContext) -> ExitCode {
    let mut folders: Vec<PathBuf> = Vec::new();
    let mut dump_folders: Vec<PathBuf> = Vec::new();
    let mut as_json = false;
    let mut i = 0;

    while i < args.len() {
        let arg = args[i];
        if arg == "--json" {
            as_json = true;
            i += 1;
        } else if arg == "--dump" {
            match require_next("library scan", arg, "<dir>", args, &mut i, out) {
                Ok(v) => dump_folders.push(PathBuf::from(v)),
                Err(code) => return code,
            }
        } else if arg.starts_with('-') {
            print_error(
                "library scan",
                &format!("unexpected argument {arg:?}"),
                None,
                out,
            );
            return exit_code(EXIT_USAGE);
        } else {
            folders.push(PathBuf::from(arg));
            i += 1;
        }
    }

    let paths = resolve_app_paths();
    let cfg = match settings::library_config(&paths.config_dir) {
        Ok(c) => Some(c),
        Err(e) if folders.is_empty() => {
            print_error("library scan", &e.to_string(), None, out);
            return exit_code(EXIT_FAIL);
        }
        Err(_) => None,
    };

    if folders.is_empty() {
        if let Some(c) = &cfg {
            folders = c.folders.clone();
        }
    }
    if dump_folders.is_empty() {
        if let Some(c) = &cfg {
            dump_folders = c.dump_folders.clone();
        }
    }

    let mut library = Library::default();
    let index = match library.scan(&folders, &dump_folders, None, None) {
        Ok(idx) => idx,
        Err(e) => {
            print_error("library scan", &e.to_string(), None, out);
            return exit_code(EXIT_FAIL);
        }
    };

    if out.is_machine() || as_json {
        match serde_json::to_value(&index) {
            Ok(val) => print_json_value(&val, out),
            Err(e) => {
                print_error("library scan", &e.to_string(), None, out);
                return exit_code(EXIT_FAIL);
            }
        }
    } else {
        render_library_scan(&index, &folders, &dump_folders, out);
    }

    exit_code(EXIT_OK)
}

fn render_library_scan(
    index: &Index,
    folders: &[PathBuf],
    dump_folders: &[PathBuf],
    out: &OutputContext,
) {
    let badge = format!("{} games, {} files", index.games.len(), index.files.len());
    let tone = if index.problems.is_empty() {
        Tone::Ok
    } else {
        Tone::Warn
    };

    let mut blocks = vec![
        Block::header_with_badge(
            "Library Scan",
            Some(format!("{} cheat folder(s)", folders.len())),
            badge,
            tone,
        ),
        Block::Fields(vec![
            (
                "Folders".to_string(),
                Cell::plain(folders.len().to_string()),
            ),
            (
                "Dump Folders".to_string(),
                Cell::plain(dump_folders.len().to_string()),
            ),
            (
                "Games".to_string(),
                Cell::info(index.games.len().to_string()),
            ),
            (
                "Files".to_string(),
                Cell::plain(index.files.len().to_string()),
            ),
            (
                "Packs".to_string(),
                Cell::plain(index.packs.len().to_string()),
            ),
            (
                "Dumps".to_string(),
                Cell::plain(index.dumps.len().to_string()),
            ),
            (
                "Problems".to_string(),
                if index.problems.is_empty() {
                    Cell::ok("0")
                } else {
                    Cell::warn(index.problems.len().to_string())
                },
            ),
        ]),
    ];

    if !index.games.is_empty() {
        let game_rows: Vec<Vec<Cell>> = index
            .games
            .iter()
            .map(|g| {
                let versions: Vec<String> = g
                    .versions
                    .iter()
                    .map(|v| {
                        if v.versions.is_empty() {
                            v.build_id.clone()
                        } else {
                            format!("{} ({})", v.versions.join("/"), v.build_id)
                        }
                    })
                    .collect();
                vec![
                    Cell::accent(g.game_id.clone()),
                    Cell::plain(g.name.as_deref().unwrap_or("-").to_string()),
                    Cell::info(if versions.is_empty() {
                        "-".to_string()
                    } else {
                        versions.join(", ")
                    }),
                    Cell::plain(g.files.len().to_string()),
                ]
            })
            .collect();

        blocks.push(Block::section("Games"));
        blocks.push(Block::Table {
            columns: vec![
                Column::new("Title ID"),
                Column::new("Name").priority(1),
                Column::new("Versions").priority(2),
                Column::new("Files").right().priority(1),
            ],
            rows: game_rows,
            empty_message: Some("No games found.".to_string()),
        });
    }

    let file_rows: Vec<Vec<Cell>> = index
        .files
        .iter()
        .map(|f| {
            let label = match &f.in_pack {
                Some(inner) => format!("{}!{inner}", f.path.display()),
                None => f.path.display().to_string(),
            };
            let status = match &f.error {
                Some(err) => Cell::err(err.to_string()),
                None => Cell::ok("ok"),
            };
            vec![
                Cell::plain(label),
                Cell::accent(if f.game_id.is_empty() {
                    "-".to_string()
                } else {
                    f.game_id.clone()
                }),
                Cell::plain(f.cheats.len().to_string()),
                Cell::plain(f.builds.len().to_string()),
                Cell::info(if f.signature.is_empty() {
                    "-".to_string()
                } else {
                    f.signature.clone()
                }),
                status,
            ]
        })
        .collect();

    blocks.push(Block::section("Files"));
    blocks.push(Block::Table {
        columns: vec![
            Column::new("File"),
            Column::new("Game ID").priority(1),
            Column::new("Cheats").right().priority(1),
            Column::new("Builds").right().priority(2),
            Column::new("Signature").priority(2),
            Column::new("Status").priority(1),
        ],
        rows: file_rows,
        empty_message: Some("No .mncf or .mncp files found.".to_string()),
    });

    if !index.problems.is_empty() {
        let items = index
            .problems
            .iter()
            .map(|(p, msg)| Cell::warn(format!("{}: {msg}", p.display())))
            .collect();
        blocks.push(Block::List {
            title: Some("Diagnostics".to_string()),
            items,
        });
    }

    if folders.is_empty() {
        blocks.push(Block::hint(
            "No library folders specified or configured; pass <folder...> or configure folders in settings.",
        ));
    }

    print_blocks(&blocks, out);
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ConvertTarget {
    Mncf,
    Atmosphere,
}

fn parse_convert_target(raw: &str) -> Option<ConvertTarget> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "mncf" => Some(ConvertTarget::Mncf),
        "atmosphere" | "atm" | "txt" => Some(ConvertTarget::Atmosphere),
        _ => None,
    }
}

fn run_cheats_convert(args: &[&str], out: &OutputContext) -> ExitCode {
    let mut input: Option<&str> = None;
    let mut output: Option<&str> = None;
    let mut to: Option<&str> = None;
    let mut author: Option<&str> = None;
    let mut title_id: Option<&str> = None;
    let mut build_id: Option<&str> = None;
    let mut as_json = false;
    let mut i = 0;

    while i < args.len() {
        let arg = args[i];
        if arg == "--json" {
            as_json = true;
            i += 1;
        } else if arg == "-o" || arg == "--output" {
            match require_next("cheats convert", arg, "<output>", args, &mut i, out) {
                Ok(v) => output = Some(v),
                Err(code) => return code,
            }
        } else if arg == "--to" {
            match require_next("cheats convert", arg, "mncf|atmosphere", args, &mut i, out) {
                Ok(v) => to = Some(v),
                Err(code) => return code,
            }
        } else if arg == "--author" {
            match require_next("cheats convert", arg, "<name>", args, &mut i, out) {
                Ok(v) => author = Some(v),
                Err(code) => return code,
            }
        } else if arg == "--title-id" {
            match require_next("cheats convert", arg, "<TID>", args, &mut i, out) {
                Ok(v) => title_id = Some(v),
                Err(code) => return code,
            }
        } else if arg == "--build-id" {
            match require_next("cheats convert", arg, "<BID>", args, &mut i, out) {
                Ok(v) => build_id = Some(v),
                Err(code) => return code,
            }
        } else if arg.starts_with('-') || input.is_some() {
            print_error(
                "cheats convert",
                &format!("unexpected argument {arg:?}"),
                None,
                out,
            );
            return exit_code(EXIT_USAGE);
        } else {
            input = Some(arg);
            i += 1;
        }
    }

    let Some(input) = input else {
        print_error("cheats convert", "missing <input>", None, out);
        return exit_code(EXIT_USAGE);
    };
    let Some(output) = output else {
        print_error("cheats convert", "missing -o <output>", None, out);
        return exit_code(EXIT_USAGE);
    };

    let target = if let Some(raw_to) = to {
        let Some(parsed) = parse_convert_target(raw_to) else {
            print_error(
                "cheats convert",
                &format!("unsupported --to format {raw_to:?} (expected mncf or atmosphere)"),
                None,
                out,
            );
            return exit_code(EXIT_USAGE);
        };
        parsed
    } else {
        let in_ext = Path::new(input)
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("");
        let out_ext = Path::new(output)
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("");
        if out_ext.eq_ignore_ascii_case("txt")
            || (in_ext.eq_ignore_ascii_case("mncf") && Path::new(output).is_dir())
        {
            ConvertTarget::Atmosphere
        } else {
            ConvertTarget::Mncf
        }
    };

    let json_mode = out.is_machine() || as_json;
    match target {
        ConvertTarget::Mncf => convert_to_mncf(
            Path::new(input),
            Path::new(output),
            author,
            title_id,
            build_id,
            json_mode,
            out,
        ),
        ConvertTarget::Atmosphere => convert_to_atmosphere(
            Path::new(input),
            Path::new(output),
            build_id,
            json_mode,
            out,
        ),
    }
}

fn convert_to_mncf(
    input: &Path,
    output: &Path,
    author: Option<&str>,
    title_id: Option<&str>,
    build_id: Option<&str>,
    json_mode: bool,
    out: &OutputContext,
) -> ExitCode {
    if output.is_dir() {
        print_error(
            "cheats convert",
            &format!(
                "{} is a directory; -o must name an .mncf file",
                output.display()
            ),
            None,
            out,
        );
        return exit_code(EXIT_USAGE);
    }

    if let Some(tid) = title_id {
        if !is_hex16(tid) {
            print_error(
                "cheats convert",
                &format!("{tid:?} is not a valid 16-hex-digit title ID"),
                None,
                out,
            );
            return exit_code(EXIT_USAGE);
        }
    }

    let found_list = rt_convert::inspect(&[input.to_path_buf()]);
    let Some(found) = found_list.into_iter().next() else {
        print_error("cheats convert", "nothing inspected", None, out);
        return exit_code(EXIT_FAIL);
    };
    if found.sources.is_empty() {
        let msg = found
            .error
            .unwrap_or_else(|| format!("no cheat sources found in {}", input.display()));
        print_error("cheats convert", &msg, None, out);
        return exit_code(EXIT_FAIL);
    }

    let game_id = if let Some(tid) = title_id {
        tid.to_uppercase()
    } else if let Some(gid) = found.sources.iter().find_map(|s| s.game_id.clone()) {
        gid
    } else {
        print_error(
            "cheats convert",
            "missing --title-id <TID> (could not infer 16-hex title ID from input path)",
            None,
            out,
        );
        return exit_code(EXIT_USAGE);
    };

    let single_source = found.sources.len() == 1;
    let sources: Vec<JobSource> = found
        .sources
        .into_iter()
        .map(|s| {
            let override_bid = build_id.and_then(|bid| {
                if single_source || s.build_id.is_none() {
                    Some(bid.to_uppercase())
                } else {
                    None
                }
            });
            JobSource {
                build_id: override_bid.or_else(|| s.build_id.clone()),
                version: s.version.clone(),
                dump: None,
                module: None,
                file: s,
            }
        })
        .collect();

    if sources.first().is_some_and(|s| s.file.kind == Kind::Mncf) && sources.len() > 1 {
        print_error(
            "cheats convert",
            "only one .mncf file can be read per conversion",
            None,
            out,
        );
        return exit_code(EXIT_FAIL);
    }

    let job = Job {
        id: 1,
        sources,
        game_id,
        name: None,
        origin: Some(found.name),
        author: author.map(str::to_string),
        values: true,
        asm: true,
        exclude: false,
    };

    let cancel = Cancel::new();
    let res = match rt_convert::run_job(&job, &cancel, &|_, _| {}) {
        Ok(r) => r,
        Err(e) => {
            print_error("cheats convert", &e.message, None, out);
            return exit_code(EXIT_FAIL);
        }
    };

    if let Some(parent) = output.parent() {
        if !parent.as_os_str().is_empty() {
            if let Err(e) = std::fs::create_dir_all(parent) {
                print_error(
                    "cheats convert",
                    &format!("{}: {e}", parent.display()),
                    None,
                    out,
                );
                return exit_code(EXIT_FAIL);
            }
        }
    }
    if let Err(e) = write_atomic(output, res.text.as_bytes()) {
        print_error("cheats convert", &e.to_string(), None, out);
        return exit_code(EXIT_FAIL);
    }

    if json_mode {
        let val = json!({
            "mode": "mncf",
            "input": input.display().to_string(),
            "output": output.display().to_string(),
            "name": res.name,
            "gameId": res.game_id,
            "gameName": res.game_name,
            "builds": res.builds,
            "cheats": res.cheats,
            "authors": res.authors,
            "warnings": res.warnings,
            "written": true,
        });
        print_json_value(&val, out);
    } else {
        let mut blocks = vec![
            Block::header_with_badge(
                "Cheats Convert",
                Some(output.display().to_string()),
                "mncf",
                Tone::Ok,
            ),
            Block::Fields(vec![
                (
                    "Input".to_string(),
                    Cell::plain(input.display().to_string()),
                ),
                (
                    "Output".to_string(),
                    Cell::accent(output.display().to_string()),
                ),
                ("Game ID".to_string(), Cell::plain(res.game_id.clone())),
                (
                    "Builds".to_string(),
                    Cell::info(res.builds.len().to_string()),
                ),
                (
                    "Cheats".to_string(),
                    Cell::plain(res.cheats.len().to_string()),
                ),
            ]),
        ];
        if !res.cheats.is_empty() {
            let rows = res
                .cheats
                .iter()
                .map(|c| {
                    let outcome_cell = match c.outcome.as_str() {
                        "pattern" | "build" => Cell::ok(c.outcome.clone()),
                        "raw" => Cell::info(c.outcome.clone()),
                        _ => Cell::warn(c.outcome.clone()),
                    };
                    vec![
                        Cell::accent(c.id.clone()),
                        Cell::plain(c.name.clone()),
                        Cell::muted(if c.build.is_empty() {
                            "-".to_string()
                        } else {
                            c.build.clone()
                        }),
                        outcome_cell,
                        Cell::plain(c.why.clone()),
                    ]
                })
                .collect();
            blocks.push(Block::section("Cheats"));
            blocks.push(Block::Table {
                columns: vec![
                    Column::new("ID"),
                    Column::new("Name").priority(1),
                    Column::new("Build").priority(2),
                    Column::new("Outcome").priority(1),
                    Column::new("Details").priority(2),
                ],
                rows,
                empty_message: None,
            });
        }
        if !res.warnings.is_empty() {
            blocks.push(Block::List {
                title: Some("Warnings".to_string()),
                items: res.warnings.iter().map(|w| Cell::warn(w.clone())).collect(),
            });
        }
        print_blocks(&blocks, out);
    }

    exit_code(EXIT_OK)
}

fn convert_to_atmosphere(
    input: &Path,
    output: &Path,
    build_id: Option<&str>,
    json_mode: bool,
    out: &OutputContext,
) -> ExitCode {
    let data = match std::fs::read(input) {
        Ok(d) => d,
        Err(e) => {
            print_error(
                "cheats convert",
                &format!("{}: {e}", input.display()),
                None,
                out,
            );
            return exit_code(EXIT_FAIL);
        }
    };
    let parsed = match mncf::load(&data, None) {
        Ok(f) => f,
        Err(e) => {
            print_error("cheats convert", &e.to_string(), None, out);
            return exit_code(EXIT_FAIL);
        }
    };

    if let Some(bid) = build_id {
        let matched = parsed.builds.iter().find(|b| {
            b.key.eq_ignore_ascii_case(bid)
                || b.module("main")
                    .is_some_and(|m| m.eq_ignore_ascii_case(bid))
        });
        let Some(build) = matched else {
            print_error(
                "cheats convert",
                &format!("no build matching {bid:?} in {}", input.display()),
                None,
                out,
            );
            return exit_code(EXIT_FAIL);
        };
        let (fname, text, report) = match mncf_convert::to_atmosphere(
            &parsed,
            &build.key,
            None,
            "raw",
            None,
            None,
            &ATMOSPHERE_LIMITS,
        ) {
            Ok(r) => r,
            Err(e) => {
                print_error("cheats convert", &e.to_string(), None, out);
                return exit_code(EXIT_FAIL);
            }
        };
        let dest = if output.is_dir() {
            output.join(&fname)
        } else {
            output.to_path_buf()
        };
        if let Some(parent) = dest.parent() {
            if !parent.as_os_str().is_empty() {
                if let Err(e) = std::fs::create_dir_all(parent) {
                    print_error(
                        "cheats convert",
                        &format!("{}: {e}", parent.display()),
                        None,
                        out,
                    );
                    return exit_code(EXIT_FAIL);
                }
            }
        }
        if let Err(e) = write_atomic(&dest, text.as_bytes()) {
            print_error("cheats convert", &e.to_string(), None, out);
            return exit_code(EXIT_FAIL);
        }
        emit_atmosphere_result(
            input,
            &parsed.game_id,
            vec![json!({
                "build": build.key,
                "path": dest.display().to_string(),
                "written": report.written.len(),
                "skipped": report.skipped.len(),
            })],
            json_mode,
            out,
        );
        return exit_code(EXIT_OK);
    }

    if parsed.builds.len() == 1 && !output.is_dir() {
        let build = &parsed.builds[0];
        let (_fname, text, report) = match mncf_convert::to_atmosphere(
            &parsed,
            &build.key,
            None,
            "raw",
            None,
            None,
            &ATMOSPHERE_LIMITS,
        ) {
            Ok(r) => r,
            Err(e) => {
                print_error("cheats convert", &e.to_string(), None, out);
                return exit_code(EXIT_FAIL);
            }
        };
        if let Some(parent) = output.parent() {
            if !parent.as_os_str().is_empty() {
                if let Err(e) = std::fs::create_dir_all(parent) {
                    print_error(
                        "cheats convert",
                        &format!("{}: {e}", parent.display()),
                        None,
                        out,
                    );
                    return exit_code(EXIT_FAIL);
                }
            }
        }
        if let Err(e) = write_atomic(output, text.as_bytes()) {
            print_error("cheats convert", &e.to_string(), None, out);
            return exit_code(EXIT_FAIL);
        }
        emit_atmosphere_result(
            input,
            &parsed.game_id,
            vec![json!({
                "build": build.key,
                "path": output.display().to_string(),
                "written": report.written.len(),
                "skipped": report.skipped.len(),
            })],
            json_mode,
            out,
        );
        return exit_code(EXIT_OK);
    }

    if output
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("txt"))
    {
        print_error(
            "cheats convert",
            &format!(
                "{} has {} builds; pass --build-id <BID> or specify an output directory for -o",
                input.display(),
                parsed.builds.len()
            ),
            None,
            out,
        );
        return exit_code(EXIT_USAGE);
    }

    let files =
        match mncf_convert::to_atmosphere_all(&parsed, None, "raw", None, None, &ATMOSPHERE_LIMITS)
        {
            Ok(f) => f,
            Err(e) => {
                print_error("cheats convert", &e.to_string(), None, out);
                return exit_code(EXIT_FAIL);
            }
        };
    if let Err(e) = std::fs::create_dir_all(output) {
        print_error(
            "cheats convert",
            &format!("{}: {e}", output.display()),
            None,
            out,
        );
        return exit_code(EXIT_FAIL);
    }

    let mut written_rows = Vec::new();
    for bf in files {
        let (Some(name), Some(text), Some(rep)) = (bf.name, bf.text, bf.report) else {
            written_rows.push(json!({
                "build": bf.build,
                "path": Value::Null,
                "written": 0,
                "skipped": 0,
                "reason": bf.reason,
            }));
            continue;
        };
        let dest = output.join(&name);
        if let Err(e) = write_atomic(&dest, text.as_bytes()) {
            print_error("cheats convert", &e.to_string(), None, out);
            return exit_code(EXIT_FAIL);
        }
        written_rows.push(json!({
            "build": bf.build,
            "path": dest.display().to_string(),
            "written": rep.written.len(),
            "skipped": rep.skipped.len(),
        }));
    }

    emit_atmosphere_result(input, &parsed.game_id, written_rows, json_mode, out);
    exit_code(EXIT_OK)
}

fn emit_atmosphere_result(
    input: &Path,
    game_id: &str,
    files: Vec<Value>,
    json_mode: bool,
    out: &OutputContext,
) {
    if json_mode {
        let val = json!({
            "mode": "atmosphere",
            "input": input.display().to_string(),
            "gameId": game_id,
            "files": files,
        });
        print_json_value(&val, out);
    } else {
        let rows: Vec<Vec<Cell>> = files
            .iter()
            .map(|f| {
                vec![
                    Cell::accent(f["build"].as_str().unwrap_or("-").to_string()),
                    Cell::plain(f["path"].as_str().unwrap_or("-").to_string()),
                    Cell::ok(f["written"].as_u64().unwrap_or(0).to_string()),
                    Cell::warn(f["skipped"].as_u64().unwrap_or(0).to_string()),
                ]
            })
            .collect();
        let blocks = vec![
            Block::header_with_badge(
                "Cheats Convert",
                Some(input.display().to_string()),
                "atmosphere",
                Tone::Ok,
            ),
            Block::Fields(vec![
                (
                    "Input".to_string(),
                    Cell::plain(input.display().to_string()),
                ),
                ("Game ID".to_string(), Cell::plain(game_id.to_string())),
                ("Files".to_string(), Cell::info(files.len().to_string())),
            ]),
            Block::section("Output Files"),
            Block::Table {
                columns: vec![
                    Column::new("Build"),
                    Column::new("Path").priority(1),
                    Column::new("Written").right().priority(1),
                    Column::new("Skipped").right().priority(2),
                ],
                rows,
                empty_message: Some("No Atmosphere files written.".to_string()),
            },
        ];
        print_blocks(&blocks, out);
    }
}

fn run_cheats_port(args: &[&str], out: &OutputContext) -> ExitCode {
    let mut mncf_path: Option<&str> = None;
    let mut old_path: Option<&str> = None;
    let mut new_path: Option<&str> = None;
    let mut out_path: Option<&str> = None;
    let mut from_key: Option<&str> = None;
    let mut version: Option<&str> = None;
    let mut replace = false;
    let mut as_json = false;
    let mut i = 0;

    while i < args.len() {
        let arg = args[i];
        if arg == "--json" {
            as_json = true;
            i += 1;
        } else if arg == "--replace" {
            replace = true;
            i += 1;
        } else if arg == "--old" {
            match require_next("cheats port", arg, "<exefs-or-main>", args, &mut i, out) {
                Ok(v) => old_path = Some(v),
                Err(code) => return code,
            }
        } else if arg == "--new" {
            match require_next("cheats port", arg, "<exefs-or-main>", args, &mut i, out) {
                Ok(v) => new_path = Some(v),
                Err(code) => return code,
            }
        } else if arg == "-o" || arg == "--output" {
            match require_next("cheats port", arg, "<out.mncf>", args, &mut i, out) {
                Ok(v) => out_path = Some(v),
                Err(code) => return code,
            }
        } else if arg == "--from" {
            match require_next("cheats port", arg, "<build-key>", args, &mut i, out) {
                Ok(v) => from_key = Some(v),
                Err(code) => return code,
            }
        } else if arg == "--version" {
            match require_next("cheats port", arg, "<ver>", args, &mut i, out) {
                Ok(v) => version = Some(v),
                Err(code) => return code,
            }
        } else if arg.starts_with('-') || mncf_path.is_some() {
            print_error(
                "cheats port",
                &format!("unexpected argument {arg:?}"),
                None,
                out,
            );
            return exit_code(EXIT_USAGE);
        } else {
            mncf_path = Some(arg);
            i += 1;
        }
    }

    let Some(mncf_path) = mncf_path else {
        print_error("cheats port", "missing <mncf>", None, out);
        return exit_code(EXIT_USAGE);
    };
    let Some(old_path) = old_path else {
        print_error("cheats port", "missing --old <exefs-or-main>", None, out);
        return exit_code(EXIT_USAGE);
    };
    let Some(new_path) = new_path else {
        print_error("cheats port", "missing --new <exefs-or-main>", None, out);
        return exit_code(EXIT_USAGE);
    };
    let Some(out_path) = out_path else {
        print_error("cheats port", "missing -o <out.mncf>", None, out);
        return exit_code(EXIT_USAGE);
    };

    let old_resolved = rt_port::main_path(Path::new(old_path));
    let new_resolved = rt_port::main_path(Path::new(new_path));
    let req = RunRequest {
        run: "cli".to_string(),
        source: PortSource {
            path: PathBuf::from(mncf_path),
            in_pack: None,
        },
        old: old_resolved,
        new: new_resolved,
        from: from_key.map(str::to_string),
        version: version.map(str::to_string),
        attempt: 0,
    };

    let cancel = Cancel::new();
    let (view, fin) = match rt_port::run(&req, &|_, _, _| {}, &cancel) {
        Ok(res) => res,
        Err(e) => {
            print_error("cheats port", &e.to_string(), None, out);
            return exit_code(EXIT_FAIL);
        }
    };

    let take: Vec<bool> = view.cheats.iter().map(|c| c.good).collect();
    if let Err(e) = rt_port::merged(&fin, &take) {
        print_error("cheats port", &e.to_string(), None, out);
        return exit_code(EXIT_FAIL);
    }

    let dest = PathBuf::from(out_path);
    if let Some(parent) = dest.parent() {
        if !parent.as_os_str().is_empty() {
            if let Err(e) = std::fs::create_dir_all(parent) {
                print_error(
                    "cheats port",
                    &format!("{}: {e}", parent.display()),
                    None,
                    out,
                );
                return exit_code(EXIT_FAIL);
            }
        }
    }

    let write_req = WriteRequest {
        run: "cli".to_string(),
        take,
        to: dest,
        replace,
    };
    let written = match rt_port::write(&fin, &write_req) {
        Ok(w) => w,
        Err(e) => {
            print_error("cheats port", &e.to_string(), None, out);
            return exit_code(EXIT_FAIL);
        }
    };

    if out.is_machine() || as_json {
        let val = json!({
            "view": view,
            "written": written,
        });
        print_json_value(&val, out);
    } else {
        render_cheats_port(&view, &written, out);
    }

    exit_code(EXIT_OK)
}

fn render_cheats_port(view: &PortView, written: &Written, out: &OutputContext) {
    let badge = format!("{}/{} fit", written.fit, written.total);
    let tone = if written.fit == written.total {
        Tone::Ok
    } else {
        Tone::Warn
    };

    let rows: Vec<Vec<Cell>> = view
        .cheats
        .iter()
        .map(|c| {
            let outcome_cell = if c.good {
                Cell::ok(c.outcome.clone())
            } else if c.raw {
                Cell::info(c.outcome.clone())
            } else {
                Cell::warn(c.outcome.clone())
            };
            let fit_cell = if c.fit_after {
                Cell::ok("yes")
            } else {
                Cell::warn("no")
            };
            let detail = if c.reason.is_empty() {
                c.words.clone()
            } else {
                format!("{} ({})", c.words, c.reason)
            };
            vec![
                Cell::accent(c.id.clone()),
                Cell::plain(c.name.clone()),
                outcome_cell,
                fit_cell,
                Cell::plain(detail),
            ]
        })
        .collect();

    let mut blocks = vec![
        Block::header_with_badge(
            "Cheats Port",
            Some(format!("{} ({})", view.name, view.game_id)),
            badge,
            tone,
        ),
        Block::Fields(vec![
            ("File".to_string(), Cell::plain(view.file.clone())),
            (
                "Old Build".to_string(),
                Cell::plain(format!("{} ({})", view.old.version, view.old.build_id)),
            ),
            (
                "New Build".to_string(),
                Cell::info(format!("{} ({})", view.new.version, view.new.build_id)),
            ),
            (
                "Output".to_string(),
                Cell::accent(written.path.display().to_string()),
            ),
            (
                "Matched / Fit".to_string(),
                Cell::plain(format!(
                    "{} taken, before {} -> after {}/{}",
                    written.taken, view.before, written.fit, written.total
                )),
            ),
        ]),
        Block::section("Cheats"),
        Block::Table {
            columns: vec![
                Column::new("ID"),
                Column::new("Name").priority(1),
                Column::new("Outcome").priority(1),
                Column::new("Fit").priority(1),
                Column::new("Details").priority(2),
            ],
            rows,
            empty_message: Some("No cheats in file.".to_string()),
        },
    ];

    if view.signed {
        blocks.push(Block::hint(
            "The original file was signed; re-sign the ported output if verification is required.",
        ));
    }

    print_blocks(&blocks, out);
}
