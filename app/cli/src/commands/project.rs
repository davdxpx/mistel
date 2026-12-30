//! Project, compatibility, patch-ops, and runtime profile command handlers.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use mistel_core::agent::{call_tool, AgentContext};
use mistel_core::display_plan::{plan_display_from_files, OperationMode, SafeInsets};
use mistel_core::error::{read as core_read, write_atomic};
use mistel_core::kit_export::{export_peanuts_kit, ExportOptions};
use mistel_core::profile_edit::{
    compile_runtime_profile, load_and_check_patches, load_runtime_profile, save_patches_toml,
    save_runtime_profile, CompileProfileReport, PatchesCheckReport, RuntimeConfigDoc,
    RuntimeSaveReport,
};
use mistel_core::project::{
    append_device_report, init_blank, init_from_dump, load_project, validate_project_tree,
    DeviceReportDraft, MistelProject, ProjectInitOptions, ProjectInitReport,
};
use mistel_core::text::Text;
use serde_json::{json, Value};

use crate::cli::{
    exit_code, ArgSpec, CommandSpec, FlagSpec, Group, Locality, EXIT_FAIL, EXIT_OK, EXIT_USAGE,
};
use crate::output::{
    print_blocks, print_error, print_json_value, Block, Cell, Column, OutputContext, OutputFormat,
    Tone,
};

const PATCH_OPS: [&str; 14] = [
    "nop",
    "ret_const",
    "mov_imm",
    "fmov_const",
    "branch_skip",
    "fps_interval",
    "fps_step",
    "aspect_float",
    "drs_bound",
    "obs_anchor",
    "engine_rule",
    "frame_step",
    "code_word",
    "obs_action",
];

use mistel_core::profile_edit::ENGINE_FAMILIES;

const MEM_MODES: [&str; 3] = ["standard", "large_pool", "sparse_heavy"];

const SPECS: &[CommandSpec] = &[
        CommandSpec {
            path: &["init"],
            aliases: &[&["project", "init"]],
            group: Group::Project,
            summary: "Initialize a new Mistel project from a dump or as a blank template",
            description: "Scaffolds a zero-game-data `mistel-project/1` folder either by inspecting a local Switch dump directory or with `--blank`.",
            locality: Locality::Offline,
            args: &[ArgSpec::optional("dump-dir", "Path to local Switch dump directory (omit when using --blank)")],
            flags: &[
                FlagSpec::option("output", Some('o'), "project-dir", "Destination Mistel project directory"),
                FlagSpec::option("name", None, "name", "Display name for the project"),
                FlagSpec::option("targets", None, "peanuts,mnmf", "Comma-separated target list (default: peanuts)"),
                FlagSpec::flag("blank", "Create a blank Mistel project without a dump directory"),
                FlagSpec::option("title-id", None, "TID", "16-hex Switch Title ID"),
                FlagSpec::option("engine", None, "eng", "Game engine hint when using --blank (e.g. ue4, unity, custom)"),
                FlagSpec::option("version", None, "ver", "Initial build version label"),
                FlagSpec::flag("force", "Overwrite existing mistel.toml if present"),
                FlagSpec::flag("json", "Emit JSON output"),
            ],
            examples: &[
                "mistel init ./dumps/0100000000ABC000 -o ./my-kit --targets peanuts,mnmf",
                "mistel project init --blank -o ./my-kit --title-id 0100000000ABC000 --engine ue4",
            ],
        },
        CommandSpec {
            path: &["project", "info"],
            aliases: &[],
            group: Group::Project,
            summary: "Show manifest, builds, capabilities, and file summary of a project",
            description: "Loads `mistel.toml` (or legacy `kit.toml`) and prints structured project metadata, registered builds, capability flags, and file inventory.",
            locality: Locality::Offline,
            args: &[ArgSpec::required("project-dir", "Path to the Mistel project directory")],
            flags: &[FlagSpec::flag("json", "Emit JSON output")],
            examples: &["mistel project info ./my-kit"],
        },
        CommandSpec {
            path: &["project", "validate"],
            aliases: &[],
            group: Group::Project,
            summary: "Validate project tree, zero-game-data contract, and manifests",
            description: "Runs tree safety checks, zero-game-data rules, manifest parsing, patch-ops validation, and display/runtime checks.",
            locality: Locality::Offline,
            args: &[ArgSpec::required("project-dir", "Path to the Mistel project directory")],
            flags: &[FlagSpec::flag("json", "Emit JSON output")],
            examples: &["mistel project validate ./my-kit"],
        },
        CommandSpec {
            path: &["project", "compat", "add-report"],
            aliases: &[],
            group: Group::Project,
            summary: "Append a verified device compatibility report to compat.toml",
            description: "Appends a `[[device_reports]]` entry to `compat.toml` and validates `pnk-compat/1` before saving atomically.",
            locality: Locality::Offline,
            args: &[ArgSpec::required("project-dir", "Path to the Mistel project directory")],
            flags: &[
                FlagSpec::option("status", None, "working|boots|issues|broken", "Observed compatibility status (also accepts playable, ingame, perfect, menus)"),
                FlagSpec::option("device", None, "device", "Device model name"),
                FlagSpec::option("confidence", None, "device-verified|community-tested|experimental", "Optional overall confidence level to record"),
                FlagSpec::option("notes", None, "text", "Optional test notes"),
                FlagSpec::option("game-version", None, "ver", "Tested game version (defaults to first build or 1.0.0)"),
                FlagSpec::option("fps", None, "num", "Optional average FPS"),
                FlagSpec::option("driver", None, "name", "Optional GPU driver name"),
                FlagSpec::flag("json", "Emit JSON output"),
            ],
            examples: &[
                "mistel project compat add-report ./my-kit --status working --device \"AYN Odin 2\" --confidence device-verified --notes \"60fps\"",
            ],
        },
        CommandSpec {
            path: &["check-patches"],
            aliases: &[&["patches", "check"]],
            group: Group::Project,
            summary: "Validate profile/patches.toml and optionally verify expect bytes against a dump",
            description: "Parses `profile/patches.toml` (`patch-ops/1`) and checks fixed offsets or byte patterns against a local Switch dump.",
            locality: Locality::Offline,
            args: &[ArgSpec::required("project-dir", "Path to the Mistel project directory")],
            flags: &[
                FlagSpec::option("dump", None, "dir", "Optional local Switch dump directory for expect verification"),
                FlagSpec::flag("json", "Emit JSON output"),
            ],
            examples: &[
                "mistel check-patches ./my-kit --dump ./dumps/0100000000ABC000",
                "mistel patches check ./my-kit",
            ],
        },
        CommandSpec {
            path: &["patches", "add-op"],
            aliases: &[],
            group: Group::Project,
            summary: "Append a typed [[op]] block to profile/patches.toml",
            description: "Safely appends a `[[op]]` block to `profile/patches.toml` (creating the `format = \"patch-ops/1\"` header if absent), validates syntax, and runs `profile.check_patches`.",
            locality: Locality::Offline,
            args: &[ArgSpec::required("project-dir", "Path to the Mistel project directory")],
            flags: &[
                FlagSpec::option("name", None, "op-name", "Typed patch-ops/1 operation name (e.g. nop, ret_const, mov_imm, fps_interval)"),
                FlagSpec::option("offset", None, "hex", "Target offset in hex (e.g. 0x1040)"),
                FlagSpec::option("bytes", None, "hex", "Patch hex bytes (e.g. \"1F 20 03 D5\" or \"1F2003D5\")"),
                FlagSpec::option("module", None, "main", "Target ExeFS module name (default: main)"),
                FlagSpec::option("expect", None, "hex", "Expected original hex bytes at offset"),
                FlagSpec::option("id", None, "id", "Optional operation identifier"),
                FlagSpec::option("dump", None, "dir", "Optional dump directory to verify against after saving"),
                FlagSpec::flag("json", "Emit JSON output"),
            ],
            examples: &[
                "mistel patches add-op ./my-kit --name nop --offset 0x1040 --bytes 1F2003D5 --expect 00000000 --id fix-wait",
            ],
        },
        CommandSpec {
            path: &["profile", "show"],
            aliases: &[],
            group: Group::Project,
            summary: "Show profile/runtime.toml and profile/game.tsv configuration",
            description: "Displays typed runtime tuning settings, GPU/NVN/host/power policies, driver overrides, legacy env, and game.tsv entries.",
            locality: Locality::Offline,
            args: &[ArgSpec::required("project-dir", "Path to the Mistel project directory")],
            flags: &[FlagSpec::flag("json", "Emit JSON output")],
            examples: &["mistel profile show ./my-kit"],
        },
        CommandSpec {
            path: &["profile", "set"],
            aliases: &[],
            group: Group::Project,
            summary: "Set a key in profile/runtime.toml atomically",
            description: "Updates a key in `profile/runtime.toml` (for example `engine.family`, `memory.mem_mode`, `policies.host.spin_budget_us`, `policies.gpu.<k>`, `driver_overrides.<backend>.<k>`, or `legacy_env.<k>`), validates `pnk-runtime/1`, and saves atomically.",
            locality: Locality::Offline,
            args: &[
                ArgSpec::required("project-dir", "Path to the Mistel project directory"),
                ArgSpec::required("section.key", "Target dotted key (e.g. memory.mem_mode, metadata.arch, or policies.host.spin_budget_us)"),
                ArgSpec::required("value", "New scalar value"),
            ],
            flags: &[FlagSpec::flag("json", "Emit JSON output")],
            examples: &[
                "mistel profile set ./my-kit memory.mem_mode large_pool",
                "mistel profile set ./my-kit metadata.arch 32",
                "mistel profile set ./my-kit policies.host.spin_budget_us 500",
            ],
        },
        CommandSpec {
            path: &["profile", "compile"],
            aliases: &[],
            group: Group::Project,
            summary: "Compile profile/runtime.toml into a verified binary profile.bin",
            description: "Compiles `profile/runtime.toml` (`pnk-runtime/1`) into a CRC-verified `profile.bin` blob (or previews its header and digest if `-o` is omitted).",
            locality: Locality::Offline,
            args: &[ArgSpec::required("project-dir", "Path to the Mistel project directory")],
            flags: &[
                FlagSpec::option("output", Some('o'), "profile.bin", "Optional output file path for profile.bin"),
                FlagSpec::flag("json", "Emit JSON output"),
            ],
            examples: &[
                "mistel profile compile ./my-kit -o ./out/profile.bin",
            ],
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
        ["init"] | ["project", "init"] => Some(handle_init(args, ctx, out)),
        ["project", "info"] => Some(handle_project_info(args, out)),
        ["project", "validate"] => Some(handle_project_validate(args, out)),
        ["project", "compat", "add-report"] => Some(handle_compat_add_report(args, out)),
        ["check-patches"] | ["patches", "check"] => Some(handle_check_patches(args, ctx, out)),
        ["patches", "add-op"] => Some(handle_patches_add_op(args, out)),
        ["profile", "show"] => Some(handle_profile_show(args, out)),
        ["profile", "set"] => Some(handle_profile_set(args, out)),
        ["profile", "compile"] => Some(handle_profile_compile(args, out)),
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

fn handle_init(args: &[&str], ctx: &AgentContext, out: &OutputContext) -> ExitCode {
    let mut dump_dir: Option<&str> = None;
    let mut output_dir: Option<&str> = None;
    let mut name: Option<&str> = None;
    let mut targets: Vec<String> = Vec::new();
    let mut title_id: Option<&str> = None;
    let mut engine: Option<&str> = None;
    let mut version: Option<&str> = None;
    let mut blank = false;
    let mut force = false;
    let mut local_json = false;
    let mut i = 0;

    while i < args.len() {
        let arg = args[i];
        if arg == "--json" {
            local_json = true;
            i += 1;
        } else if arg == "--force" {
            force = true;
            i += 1;
        } else if arg == "--blank" {
            blank = true;
            i += 1;
        } else if arg == "-o" || arg == "--output" {
            let Some(&val) = args.get(i + 1) else {
                return fail_usage("init", &format!("{arg} requires <project-dir>"), None, out);
            };
            output_dir = Some(val);
            i += 2;
        } else if arg == "--name" {
            let Some(&val) = args.get(i + 1) else {
                return fail_usage("init", "--name requires <name>", None, out);
            };
            name = Some(val);
            i += 2;
        } else if arg == "--targets" {
            let Some(&val) = args.get(i + 1) else {
                return fail_usage("init", "--targets requires <peanuts,mnmf>", None, out);
            };
            for part in val.split(',') {
                let t = part.trim();
                if !t.is_empty() {
                    targets.push(t.to_string());
                }
            }
            i += 2;
        } else if arg == "--title-id" {
            let Some(&val) = args.get(i + 1) else {
                return fail_usage("init", "--title-id requires <TID>", None, out);
            };
            title_id = Some(val);
            i += 2;
        } else if arg == "--engine" {
            let Some(&val) = args.get(i + 1) else {
                return fail_usage("init", "--engine requires <eng>", None, out);
            };
            engine = Some(val);
            i += 2;
        } else if arg == "--version" {
            let Some(&val) = args.get(i + 1) else {
                return fail_usage("init", "--version requires <ver>", None, out);
            };
            version = Some(val);
            i += 2;
        } else if arg.starts_with('-') || dump_dir.is_some() {
            return fail_usage("init", &format!("unexpected argument {arg:?}"), None, out);
        } else {
            dump_dir = Some(arg);
            i += 1;
        }
    }

    let eff = effective_out(out, local_json);
    if blank && dump_dir.is_some() {
        return fail_usage(
            "init",
            "cannot combine <dump-dir> with --blank",
            Some("Omit <dump-dir> when using --blank."),
            &eff,
        );
    }
    if !blank && dump_dir.is_none() {
        return fail_usage(
            "init",
            "missing <dump-dir>",
            Some("Pass <dump-dir> or use --blank to scaffold without a dump."),
            &eff,
        );
    }
    let Some(output_dir) = output_dir else {
        return fail_usage("init", "missing -o <project-dir>", None, &eff);
    };

    if blank {
        let opts = ProjectInitOptions {
            name: name.map(str::to_string),
            title_id: title_id.map(str::to_string),
            targets,
            version: version.map(str::to_string),
            force,
        };
        let proj_path = Path::new(output_dir);
        let rep = match init_blank(proj_path, &opts) {
            Ok(r) => r,
            Err(e) => return fail_runtime("init", &e.to_string(), None, &eff),
        };
        if let Some(eng) = engine.map(str::trim).filter(|s| !s.is_empty()) {
            if let Err(e) = apply_blank_engine(proj_path, eng) {
                return fail_runtime("init", &e, None, &eff);
            }
        }
        emit_project_init(&rep, &eff);
        return exit_code(EXIT_OK);
    }

    let dump_dir = dump_dir.expect("checked above");
    if title_id.is_some() || engine.is_some() {
        let opts = ProjectInitOptions {
            name: name.map(str::to_string),
            title_id: title_id.map(str::to_string),
            targets,
            version: version.map(str::to_string),
            force,
        };
        let proj_path = Path::new(output_dir);
        let rep = match init_from_dump(Path::new(dump_dir), proj_path, &opts) {
            Ok(r) => r,
            Err(e) => return fail_runtime("init", &e.to_string(), None, &eff),
        };
        if let Some(eng) = engine.map(str::trim).filter(|s| !s.is_empty()) {
            if let Err(e) = apply_blank_engine(proj_path, eng) {
                return fail_runtime("init", &e, None, &eff);
            }
        }
        emit_project_init(&rep, &eff);
        return exit_code(EXIT_OK);
    }

    let mut params = serde_json::Map::new();
    params.insert("dump_dir".to_string(), json!(dump_dir));
    params.insert("output_dir".to_string(), json!(output_dir));
    if let Some(n) = name {
        params.insert("name".to_string(), json!(n));
    }
    if !targets.is_empty() {
        params.insert("targets".to_string(), json!(targets));
    }
    if let Some(v) = version {
        params.insert("version".to_string(), json!(v));
    }
    params.insert("force".to_string(), json!(force));

    match call_tool(ctx, "project.init", Value::Object(params)) {
        Ok(val) => {
            if eff.is_machine() {
                print_json_value(&val, &eff);
            } else if let Ok(rep) = serde_json::from_value::<ProjectInitReport>(val) {
                render_project_init(&rep, &eff);
            }
            exit_code(EXIT_OK)
        }
        Err(e) => fail_runtime("init", &e.to_string(), None, &eff),
    }
}

fn apply_blank_engine(project_dir: &Path, engine: &str) -> Result<(), String> {
    let manifest_path = project_dir.join("mistel.toml");
    let raw = core_read(&manifest_path).map_err(|e| e.to_string())?;
    let decoded = mncf::decode(&raw).map_err(|e| e.to_string())?;
    let mut text = Text::new(&decoded);
    text.set_in_table("[game]", "engine", &mncf::write::string(engine));
    write_atomic(&manifest_path, text.text().as_bytes()).map_err(|e| e.to_string())?;

    let game_tsv_path = project_dir.join("profile").join("game.tsv");
    if game_tsv_path.is_file() {
        let tsv_raw = core_read(&game_tsv_path).map_err(|e| e.to_string())?;
        let tsv_str = mncf::decode(&tsv_raw).map_err(|e| e.to_string())?;
        let mut out_lines = Vec::new();
        let mut replaced = false;
        for line in tsv_str.lines() {
            if line.starts_with("engine\t") {
                out_lines.push(format!("engine\t{engine}"));
                replaced = true;
            } else {
                out_lines.push(line.to_string());
            }
        }
        if !replaced {
            out_lines.push(format!("engine\t{engine}"));
        }
        let mut final_tsv = out_lines.join("\n");
        final_tsv.push('\n');
        write_atomic(&game_tsv_path, final_tsv.as_bytes()).map_err(|e| e.to_string())?;
    }

    load_project(project_dir).map_err(|e| e.to_string())?;
    Ok(())
}

fn emit_project_init(rep: &ProjectInitReport, out: &OutputContext) {
    if out.is_machine() {
        if let Ok(val) = serde_json::to_value(rep) {
            print_json_value(&val, out);
        }
    } else {
        render_project_init(rep, out);
    }
}

fn render_project_init(rep: &ProjectInitReport, out: &OutputContext) {
    let badge_tone = if rep.ok { Tone::Ok } else { Tone::Err };
    let badge_label = if rep.ok { "OK" } else { "FAILED" };
    let mut fields = vec![
        (
            "Project Dir".to_string(),
            Cell::plain(rep.project_dir.display().to_string()),
        ),
        (
            "Manifest".to_string(),
            Cell::plain(rep.manifest_path.display().to_string()),
        ),
        ("Title ID".to_string(), Cell::accent(rep.title_id.as_str())),
        ("Targets".to_string(), Cell::plain(rep.targets.join(", "))),
    ];
    if !rep.builds.is_empty() {
        fields.push(("Builds".to_string(), Cell::plain(rep.builds.join(", "))));
    }

    let mut blocks = vec![
        Block::header_with_badge(
            "Project Initialized",
            Some(rep.project_dir.display().to_string()),
            badge_label,
            badge_tone,
        ),
        Block::Fields(fields),
    ];
    if !rep.created_files.is_empty() {
        blocks.push(Block::List {
            title: Some("Created Files".to_string()),
            items: rep
                .created_files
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
    print_blocks(&blocks, out);
}

fn handle_project_info(args: &[&str], out: &OutputContext) -> ExitCode {
    let mut project_dir: Option<&str> = None;
    let mut local_json = false;
    for &arg in args {
        if arg == "--json" {
            local_json = true;
        } else if arg.starts_with('-') || project_dir.is_some() {
            return fail_usage(
                "project info",
                &format!("unexpected argument {arg:?}"),
                None,
                out,
            );
        } else {
            project_dir = Some(arg);
        }
    }
    let eff = effective_out(out, local_json);
    let Some(project_dir) = project_dir else {
        return fail_usage("project info", "missing <project-dir>", None, &eff);
    };

    let tree = match validate_project_tree(Path::new(project_dir)) {
        Ok(t) => t,
        Err(e) => return fail_runtime("project info", &e.to_string(), None, &eff),
    };
    let project = &tree.project;

    if eff.is_machine() {
        let files: Vec<Value> = tree
            .files
            .iter()
            .map(|(rel, bytes)| json!({ "path": rel, "bytes": bytes.len() }))
            .collect();
        let val = json!({
            "ok": true,
            "projectDir": project_dir,
            "project": project,
            "fileCount": tree.files.len(),
            "files": files,
        });
        print_json_value(&val, &eff);
        return exit_code(EXIT_OK);
    }

    let mut targets = Vec::new();
    if project.peanuts.is_some() {
        targets.push("peanuts");
    }
    if project.mnmf.is_some() {
        targets.push("mnmf");
    }
    let total_bytes: usize = tree.files.values().map(Vec::len).sum();
    let mut fields = vec![
        ("Project Dir".to_string(), Cell::plain(project_dir)),
        (
            "Format".to_string(),
            Cell::info(project.source_format.as_str()),
        ),
        ("ID".to_string(), Cell::plain(project.id.as_str())),
        (
            "Title ID".to_string(),
            Cell::accent(project.title_id.as_str()),
        ),
        ("Version".to_string(), Cell::plain(project.version.as_str())),
        (
            "Platform".to_string(),
            Cell::plain(project.game.platform.as_str()),
        ),
        (
            "Engine".to_string(),
            Cell::plain(project.game.engine.as_str()),
        ),
        (
            "Targets".to_string(),
            Cell::plain(if targets.is_empty() {
                "-".to_string()
            } else {
                targets.join(", ")
            }),
        ),
        (
            "Files".to_string(),
            Cell::plain(format!(
                "{} files ({} bytes)",
                tree.files.len(),
                total_bytes
            )),
        ),
    ];
    if let Some(ref p) = project.peanuts {
        if !p.needs.is_empty() {
            fields.push(("ABI Needs".to_string(), Cell::plain(p.needs.join(", "))));
        }
    }
    if let Some(ref marker) = project.game.romfs_marker {
        fields.push(("RomFS Marker".to_string(), Cell::plain(marker.as_str())));
    }
    if let Some(ref summary) = project.summary {
        fields.push(("Summary".to_string(), Cell::muted(summary.as_str())));
    }

    let build_rows: Vec<Vec<Cell>> = project
        .builds
        .values()
        .map(|b| {
            let status_tone = match b.status.as_str() {
                "verified" => Tone::Ok,
                "supported" => Tone::Info,
                "experimental" => Tone::Warn,
                _ => Tone::Muted,
            };
            vec![
                Cell::plain(b.version.as_str()),
                Cell::new(b.status.as_str(), status_tone),
                Cell::plain(b.main.as_str()),
                Cell::muted(b.sdk.as_deref().unwrap_or("-")),
                Cell::muted(b.shaders.as_deref().unwrap_or("-")),
                Cell::muted(b.seeds.as_deref().unwrap_or("-")),
            ]
        })
        .collect();

    let caps = capability_rows(project);
    let file_rows: Vec<Vec<Cell>> = tree
        .files
        .iter()
        .map(|(rel, bytes)| {
            vec![
                Cell::plain(rel.as_str()),
                Cell::muted(format!("{}", bytes.len())),
            ]
        })
        .collect();

    let blocks = vec![
        Block::header_with_badge(
            project.name.as_str(),
            Some(format!("{} | {}", project.title_id, project.id)),
            project.source_format.as_str(),
            Tone::Info,
        ),
        Block::Fields(fields),
        Block::section("Builds"),
        Block::Table {
            columns: vec![
                Column::new("Version"),
                Column::new("Status"),
                Column::new("Main Build ID").priority(1),
                Column::new("SDK Build ID").priority(2),
                Column::new("Shaders").priority(2),
                Column::new("Seeds").priority(3),
            ],
            rows: build_rows,
            empty_message: Some("No builds registered.".to_string()),
        },
        Block::section("Capabilities"),
        Block::Table {
            columns: vec![Column::new("Capability"), Column::new("Enabled")],
            rows: caps,
            empty_message: None,
        },
        Block::section("Module Files"),
        Block::Table {
            columns: vec![Column::new("Path"), Column::new("Bytes").right()],
            rows: file_rows,
            empty_message: Some("No module files.".to_string()),
        },
    ];
    print_blocks(&blocks, &eff);
    exit_code(EXIT_OK)
}

fn capability_rows(project: &MistelProject) -> Vec<Vec<Cell>> {
    let c = &project.capabilities;
    [
        ("runtime_tuning", c.runtime_tuning),
        ("typed_patches", c.typed_patches),
        ("raw_code_cuts", c.raw_code_cuts),
        ("content_recipes", c.content_recipes),
        ("native_screen_fill", c.native_screen_fill),
        ("custom_readers", c.custom_readers),
        ("anchors", c.anchors),
    ]
    .into_iter()
    .map(|(name, enabled)| {
        vec![
            Cell::plain(name),
            if enabled {
                Cell::ok("true")
            } else {
                Cell::muted("false")
            },
        ]
    })
    .collect()
}

fn handle_project_validate(args: &[&str], out: &OutputContext) -> ExitCode {
    let mut project_dir: Option<&str> = None;
    let mut local_json = false;
    for &arg in args {
        if arg == "--json" {
            local_json = true;
        } else if arg.starts_with('-') || project_dir.is_some() {
            return fail_usage(
                "project validate",
                &format!("unexpected argument {arg:?}"),
                None,
                out,
            );
        } else {
            project_dir = Some(arg);
        }
    }
    let eff = effective_out(out, local_json);
    let Some(project_dir) = project_dir else {
        return fail_usage("project validate", "missing <project-dir>", None, &eff);
    };

    let proj_path = Path::new(project_dir);
    let mut issues: Vec<(String, String, String)> = Vec::new();
    let mut file_count = 0usize;
    let mut total_bytes = 0usize;
    let mut module_counts: BTreeMap<String, usize> = BTreeMap::new();
    let mut title_id: Option<String> = None;
    let mut format_str: Option<String> = None;

    match validate_project_tree(proj_path) {
        Ok(tree) => {
            title_id = Some(tree.project.title_id.clone());
            format_str = Some(tree.project.source_format.as_str().to_string());
            file_count = tree.files.len();
            total_bytes = tree.files.values().map(Vec::len).sum();
            for rel in tree.files.keys() {
                let top = rel.split('/').next().unwrap_or(rel).to_string();
                *module_counts.entry(top).or_insert(0) += 1;
            }

            if let Ok(rep) = load_and_check_patches(proj_path, None) {
                if !rep.valid {
                    issues.push((
                        "error".to_string(),
                        "profile/patches.toml".to_string(),
                        rep.parse_error
                            .unwrap_or_else(|| "patch-ops/1 validation failed".to_string()),
                    ));
                }
            }

            let rt_path = proj_path.join("profile").join("runtime.toml");
            if rt_path.is_file() {
                if let Err(e) = load_runtime_profile(proj_path) {
                    issues.push((
                        "error".to_string(),
                        "profile/runtime.toml".to_string(),
                        e.to_string(),
                    ));
                }
            }

            let screen_path = proj_path.join("display").join("screen.toml");
            if screen_path.is_file() {
                if let Err(e) = plan_display_from_files(
                    &screen_path,
                    "16:9",
                    OperationMode::Handheld,
                    SafeInsets::default(),
                    None,
                    None,
                ) {
                    issues.push((
                        "error".to_string(),
                        "display/screen.toml".to_string(),
                        e.to_string(),
                    ));
                }
            }

            if tree.project.peanuts.is_some()
                || matches!(
                    tree.project.source_format,
                    mistel_core::project::ProjectSourceFormat::LegacyPnk1
                )
            {
                let dry_out = dummy_outside_output(proj_path, "mistel-validate.pnk");
                if let Err(e) =
                    export_peanuts_kit(proj_path, &dry_out, ExportOptions { dry_run: true })
                {
                    issues.push((
                        "error".to_string(),
                        "target:peanuts".to_string(),
                        e.to_string(),
                    ));
                }
            }
        }
        Err(e) => {
            issues.push((
                "error".to_string(),
                "project_tree".to_string(),
                e.to_string(),
            ));
        }
    }

    let ok = issues.is_empty();
    if eff.is_machine() {
        let issue_vals: Vec<Value> = issues
            .iter()
            .map(|(lvl, scope, msg)| json!({ "level": lvl, "scope": scope, "message": msg }))
            .collect();
        let val = json!({
            "ok": ok,
            "projectDir": project_dir,
            "format": format_str,
            "titleId": title_id,
            "fileCount": file_count,
            "totalBytes": total_bytes,
            "modules": module_counts,
            "issues": issue_vals,
        });
        print_json_value(&val, &eff);
    } else {
        let mut fields = vec![
            ("Project Dir".to_string(), Cell::plain(project_dir)),
            (
                "Valid".to_string(),
                if ok { Cell::ok("yes") } else { Cell::err("no") },
            ),
            (
                "Files".to_string(),
                Cell::plain(format!("{file_count} ({total_bytes} bytes)")),
            ),
            ("Issues".to_string(), Cell::plain(issues.len().to_string())),
        ];
        if let Some(ref tid) = title_id {
            fields.insert(1, ("Title ID".to_string(), Cell::accent(tid.as_str())));
        }
        if let Some(ref fmt) = format_str {
            fields.insert(1, ("Format".to_string(), Cell::info(fmt.as_str())));
        }

        let issue_rows: Vec<Vec<Cell>> = issues
            .iter()
            .map(|(lvl, scope, msg)| {
                let cell = if lvl == "error" {
                    Cell::err(lvl.as_str())
                } else {
                    Cell::warn(lvl.as_str())
                };
                vec![cell, Cell::plain(scope.as_str()), Cell::plain(msg.as_str())]
            })
            .collect();

        let blocks = vec![
            Block::header_with_badge(
                "Project Validation",
                Some(project_dir.to_string()),
                if ok { "PASS" } else { "FAIL" },
                if ok { Tone::Ok } else { Tone::Err },
            ),
            Block::Fields(fields),
            Block::section("Validation Issues"),
            Block::Table {
                columns: vec![
                    Column::new("Level"),
                    Column::new("Scope"),
                    Column::new("Message").priority(1),
                ],
                rows: issue_rows,
                empty_message: Some("No issues found.".to_string()),
            },
        ];
        print_blocks(&blocks, &eff);
    }

    if ok {
        exit_code(EXIT_OK)
    } else {
        exit_code(EXIT_FAIL)
    }
}

fn dummy_outside_output(project_dir: &Path, filename: &str) -> PathBuf {
    let parent = project_dir
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    parent.join(filename)
}

fn normalize_compat_status(raw: &str) -> Option<&'static str> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "working" | "playable" => Some("playable"),
        "perfect" => Some("perfect"),
        "issues" | "ingame" => Some("ingame"),
        "menus" => Some("menus"),
        "boots" => Some("boots"),
        "broken" => Some("broken"),
        _ => None,
    }
}

fn normalize_compat_confidence(raw: &str) -> Option<&'static str> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "device-verified" => Some("device-verified"),
        "community-tested" => Some("community-tested"),
        "experimental" => Some("experimental"),
        _ => None,
    }
}

fn handle_compat_add_report(args: &[&str], out: &OutputContext) -> ExitCode {
    let mut project_dir: Option<&str> = None;
    let mut status_raw: Option<&str> = None;
    let mut device: Option<&str> = None;
    let mut confidence_raw: Option<&str> = None;
    let mut notes: Option<&str> = None;
    let mut game_version: Option<&str> = None;
    let mut fps_avg: Option<f64> = None;
    let mut driver: Option<&str> = None;
    let mut local_json = false;
    let mut i = 0;

    while i < args.len() {
        let arg = args[i];
        if arg == "--json" {
            local_json = true;
            i += 1;
        } else if matches!(
            arg,
            "--status"
                | "--device"
                | "--confidence"
                | "--notes"
                | "--game-version"
                | "--fps"
                | "--driver"
        ) {
            let Some(&val) = args.get(i + 1) else {
                return fail_usage(
                    "project compat add-report",
                    &format!("{arg} requires a value"),
                    None,
                    out,
                );
            };
            match arg {
                "--status" => status_raw = Some(val),
                "--device" => device = Some(val),
                "--confidence" => confidence_raw = Some(val),
                "--notes" => notes = Some(val),
                "--game-version" => game_version = Some(val),
                "--fps" => match val.trim().parse::<f64>() {
                    Ok(v) if v.is_finite() && v >= 0.0 => fps_avg = Some(v),
                    _ => {
                        return fail_usage(
                            "project compat add-report",
                            &format!("invalid --fps value {val:?}"),
                            None,
                            out,
                        );
                    }
                },
                "--driver" => driver = Some(val),
                _ => {}
            }
            i += 2;
        } else if arg.starts_with('-') || project_dir.is_some() {
            return fail_usage(
                "project compat add-report",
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
        return fail_usage(
            "project compat add-report",
            "missing <project-dir>",
            None,
            &eff,
        );
    };
    let Some(status_raw) = status_raw else {
        return fail_usage(
            "project compat add-report",
            "missing --status <working|boots|issues|broken>",
            None,
            &eff,
        );
    };
    let Some(norm_status) = normalize_compat_status(status_raw) else {
        return fail_usage(
            "project compat add-report",
            &format!(
                "invalid --status {status_raw:?} (expected working, boots, issues, broken, playable, ingame, menus, or perfect)"
            ),
            None,
            &eff,
        );
    };
    let Some(device) = device.map(str::trim).filter(|s| !s.is_empty()) else {
        return fail_usage(
            "project compat add-report",
            "missing --device <device>",
            None,
            &eff,
        );
    };
    let confidence = match confidence_raw {
        Some(raw) => match normalize_compat_confidence(raw) {
            Some(c) => Some(c),
            None => {
                return fail_usage(
                    "project compat add-report",
                    &format!(
                        "invalid --confidence {raw:?} (expected device-verified, community-tested, or experimental)"
                    ),
                    None,
                    &eff,
                );
            }
        },
        None => None,
    };

    let proj_path = Path::new(project_dir);
    let loaded = load_project(proj_path).ok();
    let resolved_game_version = game_version
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .or_else(|| {
            loaded
                .as_ref()
                .and_then(|p| p.builds.keys().next().cloned())
        })
        .unwrap_or_else(|| "1.0.0".to_string());
    let kit_version = loaded
        .as_ref()
        .map(|p| p.version.clone())
        .filter(|v| !v.trim().is_empty());

    let draft = DeviceReportDraft {
        device: device.to_string(),
        soc: None,
        gpu: None,
        driver: driver.map(str::to_string),
        game_version: resolved_game_version.clone(),
        kit_version,
        app_version: None,
        status: norm_status.to_string(),
        fps_avg,
        fps_p1: None,
        temp_c_avg: None,
        temp_c_peak: None,
        power_w_avg: None,
        cpu_frame_ms: None,
        gpu_frame_ms: None,
        ram_peak_mb: None,
        ram_drift_mb_per_min: None,
        render_passes_avg: None,
        screen_shape: None,
        tested_on: None,
        notes: notes.map(str::to_string),
    };

    if let Err(e) = append_device_report(proj_path, &draft) {
        return fail_runtime("project compat add-report", &e.to_string(), None, &eff);
    }

    if let Some(conf) = confidence {
        let compat_path = proj_path.join("compat.toml");
        if let Err(e) = update_compat_confidence(&compat_path, conf) {
            return fail_runtime("project compat add-report", &e, None, &eff);
        }
    }

    let compat_path = proj_path.join("compat.toml");
    if eff.is_machine() {
        let val = json!({
            "ok": true,
            "projectDir": project_dir,
            "compatPath": compat_path.display().to_string(),
            "device": device,
            "status": norm_status,
            "requestedStatus": status_raw,
            "confidence": confidence,
            "gameVersion": resolved_game_version,
            "notes": notes,
        });
        print_json_value(&val, &eff);
    } else {
        let mut fields = vec![
            (
                "Compat File".to_string(),
                Cell::plain(compat_path.display().to_string()),
            ),
            ("Device".to_string(), Cell::accent(device)),
            ("Status".to_string(), Cell::ok(norm_status)),
            (
                "Game Version".to_string(),
                Cell::plain(resolved_game_version.as_str()),
            ),
        ];
        if let Some(c) = confidence {
            fields.push(("Confidence".to_string(), Cell::info(c)));
        }
        if let Some(n) = notes {
            fields.push(("Notes".to_string(), Cell::plain(n)));
        }
        print_blocks(
            &[
                Block::header_with_badge(
                    "Device Report Added",
                    Some(project_dir.to_string()),
                    "SAVED",
                    Tone::Ok,
                ),
                Block::Fields(fields),
            ],
            &eff,
        );
    }
    exit_code(EXIT_OK)
}

fn update_compat_confidence(compat_path: &Path, confidence: &str) -> Result<(), String> {
    let raw = core_read(compat_path).map_err(|e| e.to_string())?;
    let decoded = mncf::decode(&raw).map_err(|e| e.to_string())?;
    let mut text = Text::new(&decoded);
    text.set_in_table("[overall]", "confidence", &mncf::write::string(confidence));
    write_atomic(compat_path, text.text().as_bytes()).map_err(|e| e.to_string())
}

fn handle_check_patches(args: &[&str], ctx: &AgentContext, out: &OutputContext) -> ExitCode {
    let mut project_dir: Option<&str> = None;
    let mut dump_dir: Option<&str> = None;
    let mut local_json = false;
    let mut i = 0;

    while i < args.len() {
        let arg = args[i];
        if arg == "--json" {
            local_json = true;
            i += 1;
        } else if arg == "--dump" {
            let Some(&val) = args.get(i + 1) else {
                return fail_usage("check-patches", "--dump requires <dir>", None, out);
            };
            dump_dir = Some(val);
            i += 2;
        } else if arg.starts_with('-') || project_dir.is_some() {
            return fail_usage(
                "check-patches",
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
        return fail_usage("check-patches", "missing <project-dir>", None, &eff);
    };

    let mut params = serde_json::Map::new();
    params.insert("project_dir".to_string(), json!(project_dir));
    if let Some(d) = dump_dir {
        params.insert("dump_dir".to_string(), json!(d));
    }
    match call_tool(ctx, "profile.check_patches", Value::Object(params)) {
        Ok(val) => {
            let valid = val.get("valid").and_then(Value::as_bool).unwrap_or(false);
            if eff.is_machine() {
                print_json_value(&val, &eff);
            } else if let Ok(rep) = serde_json::from_value::<PatchesCheckReport>(val) {
                render_patches_check(&rep, project_dir, &eff);
            }
            if valid {
                exit_code(EXIT_OK)
            } else {
                exit_code(EXIT_FAIL)
            }
        }
        Err(e) => fail_runtime("check-patches", &e.to_string(), None, &eff),
    }
}

fn render_patches_check(rep: &PatchesCheckReport, project_dir: &str, out: &OutputContext) {
    let badge_label = if rep.valid { "VALID" } else { "INVALID" };
    let badge_tone = if rep.valid { Tone::Ok } else { Tone::Err };

    let mut fields = vec![
        (
            "Patches File".to_string(),
            if rep.present {
                Cell::ok("present")
            } else {
                Cell::muted("missing")
            },
        ),
        (
            "Valid".to_string(),
            if rep.valid {
                Cell::ok("yes")
            } else {
                Cell::err("no")
            },
        ),
        (
            "Typed Ops".to_string(),
            Cell::plain(rep.typed_op_count.to_string()),
        ),
        (
            "Raw Cuts".to_string(),
            Cell::plain(rep.raw_cut_count.to_string()),
        ),
    ];
    if let Some(ref err) = rep.parse_error {
        fields.push(("Parse Error".to_string(), Cell::err(err.as_str())));
    }
    if rep.dump_checked {
        fields.push((
            "Dump Match".to_string(),
            Cell::plain(format!(
                "{} ok, {} failed",
                rep.matched_count, rep.failed_count
            )),
        ));
    }

    let rows: Vec<Vec<Cell>> = rep
        .items
        .iter()
        .map(|item| {
            let status_cell = match item.status.as_str() {
                "ok" => Cell::ok(item.status.as_str()),
                "no_dump" | "no_site" => Cell::warn(item.status.as_str()),
                _ => Cell::err(item.status.as_str()),
            };
            let label = item.id.as_deref().unwrap_or(&item.op_name);
            vec![
                status_cell,
                Cell::plain(label),
                Cell::muted(item.kind.as_str()),
                Cell::plain(item.module.as_str()),
                Cell::plain(item.site_desc.as_str()),
                Cell::muted(item.detail.as_str()),
            ]
        })
        .collect();

    let blocks = vec![
        Block::header_with_badge(
            "Patch Operations Check",
            Some(project_dir.to_string()),
            badge_label,
            badge_tone,
        ),
        Block::Fields(fields),
        Block::section("Patch Items"),
        Block::Table {
            columns: vec![
                Column::new("Status"),
                Column::new("ID / Op"),
                Column::new("Kind"),
                Column::new("Module"),
                Column::new("Site").priority(1),
                Column::new("Detail").priority(2),
            ],
            rows,
            empty_message: Some("No patch operations defined.".to_string()),
        },
    ];
    print_blocks(&blocks, out);
}

fn parse_hex_offset(raw: &str) -> Option<u64> {
    let trimmed = raw.trim();
    let hex = trimmed
        .strip_prefix("0x")
        .or_else(|| trimmed.strip_prefix("0X"))
        .unwrap_or(trimmed);
    if hex.is_empty() || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    u64::from_str_radix(hex, 16).ok()
}

fn normalize_hex_bytes(raw: &str) -> Option<Vec<u8>> {
    let compact: String = raw
        .split(|c: char| c.is_ascii_whitespace())
        .collect::<Vec<_>>()
        .join("");
    if compact.is_empty()
        || compact.len() % 2 != 0
        || !compact.bytes().all(|b| b.is_ascii_hexdigit())
    {
        return None;
    }
    let mut out = Vec::with_capacity(compact.len() / 2);
    for chunk in compact.as_bytes().chunks_exact(2) {
        let hi = (chunk[0] as char).to_digit(16)? as u8;
        let lo = (chunk[1] as char).to_digit(16)? as u8;
        out.push((hi << 4) | lo);
    }
    Some(out)
}

fn format_hex_bytes(bytes: &[u8]) -> String {
    bytes
        .iter()
        .map(|b| format!("{b:02X}"))
        .collect::<Vec<_>>()
        .join(" ")
}

fn handle_patches_add_op(args: &[&str], out: &OutputContext) -> ExitCode {
    let mut project_dir: Option<&str> = None;
    let mut op_name: Option<&str> = None;
    let mut offset_raw: Option<&str> = None;
    let mut bytes_raw: Option<&str> = None;
    let mut module_name: &str = "main";
    let mut expect_raw: Option<&str> = None;
    let mut op_id: Option<&str> = None;
    let mut dump_dir: Option<&str> = None;
    let mut local_json = false;
    let mut i = 0;

    while i < args.len() {
        let arg = args[i];
        if arg == "--json" {
            local_json = true;
            i += 1;
        } else if matches!(
            arg,
            "--name" | "--offset" | "--bytes" | "--module" | "--expect" | "--id" | "--dump"
        ) {
            let Some(&val) = args.get(i + 1) else {
                return fail_usage(
                    "patches add-op",
                    &format!("{arg} requires a value"),
                    None,
                    out,
                );
            };
            match arg {
                "--name" => op_name = Some(val),
                "--offset" => offset_raw = Some(val),
                "--bytes" => bytes_raw = Some(val),
                "--module" => module_name = val,
                "--expect" => expect_raw = Some(val),
                "--id" => op_id = Some(val),
                "--dump" => dump_dir = Some(val),
                _ => {}
            }
            i += 2;
        } else if arg.starts_with('-') || project_dir.is_some() {
            return fail_usage(
                "patches add-op",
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
        return fail_usage("patches add-op", "missing <project-dir>", None, &eff);
    };
    let Some(op_name) = op_name.map(str::trim).filter(|s| !s.is_empty()) else {
        return fail_usage("patches add-op", "missing --name <op-name>", None, &eff);
    };
    if !PATCH_OPS.contains(&op_name) {
        return fail_usage(
            "patches add-op",
            &format!("unknown patch-ops/1 operation {op_name:?}"),
            Some(&format!("Valid operations: {}", PATCH_OPS.join(", "))),
            &eff,
        );
    }
    let Some(offset_raw) = offset_raw else {
        return fail_usage("patches add-op", "missing --offset <hex>", None, &eff);
    };
    let Some(offset) = parse_hex_offset(offset_raw) else {
        return fail_usage(
            "patches add-op",
            &format!("invalid hex offset {offset_raw:?}"),
            None,
            &eff,
        );
    };
    let Some(bytes_raw) = bytes_raw else {
        return fail_usage("patches add-op", "missing --bytes <hex>", None, &eff);
    };
    let Some(patch_bytes) = normalize_hex_bytes(bytes_raw) else {
        return fail_usage(
            "patches add-op",
            &format!("invalid hex byte string {bytes_raw:?} for --bytes"),
            None,
            &eff,
        );
    };
    let expect_bytes = match expect_raw {
        Some(raw) => match normalize_hex_bytes(raw) {
            Some(b) => b,
            None => {
                return fail_usage(
                    "patches add-op",
                    &format!("invalid hex byte string {raw:?} for --expect"),
                    None,
                    &eff,
                );
            }
        },
        None => {
            let n = if patch_bytes.len() % 4 == 0 && !patch_bytes.is_empty() {
                patch_bytes.len()
            } else {
                4
            };
            vec![0u8; n]
        }
    };

    let proj_path = Path::new(project_dir);
    if let Err(e) = load_project(proj_path) {
        return fail_runtime("patches add-op", &e.to_string(), None, &eff);
    }
    let profile_dir = proj_path.join("profile");
    if let Err(e) = std::fs::create_dir_all(&profile_dir) {
        return fail_runtime("patches add-op", &e.to_string(), None, &eff);
    }

    let patches_path = profile_dir.join("patches.toml");
    let mut doc = if patches_path.is_file() {
        match core_read(&patches_path).and_then(|b| Ok(mncf::decode(&b)?)) {
            Ok(s) => s,
            Err(e) => return fail_runtime("patches add-op", &e.to_string(), None, &eff),
        }
    } else {
        "format = \"patch-ops/1\"\n".to_string()
    };

    while doc.ends_with("\n\n") {
        doc.pop();
    }
    if !doc.ends_with('\n') {
        doc.push('\n');
    }
    doc.push('\n');

    let mut block = String::from("[[op]]\n");
    if let Some(id) = op_id.map(str::trim).filter(|s| !s.is_empty()) {
        block.push_str(&format!("id = {}\n", mncf::write::string(id)));
    }
    block.push_str(&format!("op = {}\n", mncf::write::string(op_name)));
    block.push_str(&format!(
        "module = {}\n",
        mncf::write::string(module_name.trim())
    ));
    block.push_str(&format!("site = 0x{offset:X}\n"));
    block.push_str(&format!(
        "expect = {}\n",
        mncf::write::string(&format_hex_bytes(&expect_bytes))
    ));
    block.push_str(&format!(
        "bytes = {}\n",
        mncf::write::string(&format_hex_bytes(&patch_bytes))
    ));

    match op_name {
        "nop" => {
            let count = (expect_bytes.len() / 4).clamp(1, 8);
            block.push_str(&format!("count = {count}\n"));
        }
        "ret_const" => block.push_str("value = 1\n"),
        "mov_imm" => {
            block.push_str("reg = \"w0\"\n");
            block.push_str("value = 1\n");
        }
        "fmov_const" => {
            block.push_str("reg = \"s0\"\n");
            block.push_str("value = 1.0\n");
        }
        "branch_skip" => block.push_str("delta_insns = 1\n"),
        "fps_interval" => block.push_str("mode = \"from_target_fps\"\n"),
        "fps_step" => {
            block.push_str("step_kind = \"dt_clamp\"\n");
            block.push_str("target_fps = 60\n");
        }
        "aspect_float" => block.push_str("formula = \"ratio\"\n"),
        "drs_bound" => {
            block.push_str("min_scale = 0.5\n");
            block.push_str("max_scale = 1.0\n");
        }
        "obs_anchor" => block.push_str("name = \"game.frame.present\"\n"),
        "engine_rule" => {
            block.push_str("rule_name = \"default\"\n");
            block.push_str("expected_count = 1\n");
        }
        _ => {}
    }

    doc.push_str(&block);

    let report = match save_patches_toml(proj_path, &doc, dump_dir.map(Path::new)) {
        Ok(r) => r,
        Err(e) => return fail_runtime("patches add-op", &e.to_string(), None, &eff),
    };

    if eff.is_machine() {
        let val = json!({
            "ok": true,
            "patchesPath": patches_path.display().to_string(),
            "addedOp": {
                "id": op_id,
                "op": op_name,
                "module": module_name.trim(),
                "offset": format!("0x{offset:X}"),
                "bytes": format_hex_bytes(&patch_bytes),
                "expect": format_hex_bytes(&expect_bytes),
            },
            "check": report,
        });
        print_json_value(&val, &eff);
    } else {
        let mut fields = vec![
            (
                "Patches File".to_string(),
                Cell::plain(patches_path.display().to_string()),
            ),
            ("Op".to_string(), Cell::accent(op_name)),
            ("Module".to_string(), Cell::plain(module_name.trim())),
            ("Site".to_string(), Cell::plain(format!("0x{offset:X}"))),
            (
                "Bytes".to_string(),
                Cell::plain(format_hex_bytes(&patch_bytes)),
            ),
            (
                "Expect".to_string(),
                Cell::plain(format_hex_bytes(&expect_bytes)),
            ),
            (
                "Total Typed Ops".to_string(),
                Cell::plain(report.typed_op_count.to_string()),
            ),
        ];
        if let Some(id) = op_id {
            fields.insert(1, ("ID".to_string(), Cell::info(id)));
        }
        print_blocks(
            &[
                Block::header_with_badge(
                    "Patch Operation Added",
                    Some(project_dir.to_string()),
                    if report.valid { "VALID" } else { "CHECK" },
                    if report.valid { Tone::Ok } else { Tone::Warn },
                ),
                Block::Fields(fields),
            ],
            &eff,
        );
    }
    exit_code(EXIT_OK)
}

fn read_game_tsv(project_dir: &Path) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    let path = project_dir.join("profile").join("game.tsv");
    let Ok(bytes) = core_read(&path) else {
        return map;
    };
    let Ok(text) = mncf::decode(&bytes) else {
        return map;
    };
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if let Some((k, v)) = trimmed.split_once('\t') {
            map.insert(k.trim().to_string(), v.trim().to_string());
        }
    }
    map
}

fn handle_profile_show(args: &[&str], out: &OutputContext) -> ExitCode {
    let mut project_dir: Option<&str> = None;
    let mut local_json = false;
    for &arg in args {
        if arg == "--json" {
            local_json = true;
        } else if arg.starts_with('-') || project_dir.is_some() {
            return fail_usage(
                "profile show",
                &format!("unexpected argument {arg:?}"),
                None,
                out,
            );
        } else {
            project_dir = Some(arg);
        }
    }
    let eff = effective_out(out, local_json);
    let Some(project_dir) = project_dir else {
        return fail_usage("profile show", "missing <project-dir>", None, &eff);
    };

    let proj_path = Path::new(project_dir);
    let doc = match load_runtime_profile(proj_path) {
        Ok(d) => d,
        Err(e) => return fail_runtime("profile show", &e.to_string(), None, &eff),
    };
    let game_tsv = read_game_tsv(proj_path);

    if eff.is_machine() {
        let val = json!({
            "ok": true,
            "projectDir": project_dir,
            "runtime": doc,
            "gameTsv": game_tsv,
        });
        print_json_value(&val, &eff);
        return exit_code(EXIT_OK);
    }

    let fields = vec![
        (
            "runtime.toml".to_string(),
            if doc.present {
                Cell::ok("present")
            } else {
                Cell::muted("not created (using defaults)")
            },
        ),
        (
            "engine.family".to_string(),
            Cell::accent(doc.engine_family.as_str()),
        ),
        (
            "engine.preset".to_string(),
            Cell::plain(doc.engine_preset.as_deref().unwrap_or("-")),
        ),
        (
            "metadata.arch".to_string(),
            Cell::plain(if doc.arch == Some(32) {
                "32-bit"
            } else {
                "64-bit"
            }),
        ),
        (
            "memory.mem_mode".to_string(),
            Cell::plain(doc.mem_mode.as_deref().unwrap_or("standard")),
        ),
        (
            "memory.mem_reserve".to_string(),
            Cell::plain(
                doc.mem_reserve
                    .map(|v| format!("{v} (0x{v:X})"))
                    .unwrap_or_else(|| "-".to_string()),
            ),
        ),
        (
            "memory.mem_alias".to_string(),
            Cell::plain(
                doc.mem_alias
                    .map(|v| format!("{v} (0x{v:X})"))
                    .unwrap_or_else(|| "-".to_string()),
            ),
        ),
        (
            "memory.sys_resource".to_string(),
            Cell::plain(
                doc.sys_resource
                    .map(|v| format!("{v} (0x{v:X})"))
                    .unwrap_or_else(|| "-".to_string()),
            ),
        ),
        (
            "memory.app_pool_bytes".to_string(),
            Cell::plain(
                doc.app_pool_bytes
                    .map(|v| v.to_string())
                    .unwrap_or_else(|| "-".to_string()),
            ),
        ),
        (
            "memory.heap_size_bytes".to_string(),
            Cell::plain(
                doc.heap_size_bytes
                    .map(|v| v.to_string())
                    .unwrap_or_else(|| "-".to_string()),
            ),
        ),
        (
            "memory.stack_size_kb".to_string(),
            Cell::plain(
                doc.stack_size_kb
                    .map(|v| v.to_string())
                    .unwrap_or_else(|| "-".to_string()),
            ),
        ),
        (
            "spin_budget_us".to_string(),
            Cell::plain(
                doc.spin_budget_us
                    .map(|v| v.to_string())
                    .unwrap_or_else(|| "-".to_string()),
            ),
        ),
        (
            "engine_baseline".to_string(),
            Cell::plain(
                doc.engine_baseline
                    .map(|v| v.to_string())
                    .unwrap_or_else(|| "-".to_string()),
            ),
        ),
    ];

    let mut kv_rows: Vec<Vec<Cell>> = Vec::new();
    for (section, map) in [
        ("policies.gpu", &doc.policies_gpu),
        ("policies.nvn", &doc.policies_nvn),
        ("policies.host", &doc.policies_host),
        ("policies.power", &doc.policies_power),
        ("legacy_env", &doc.legacy_env),
    ] {
        for (k, v) in map {
            kv_rows.push(vec![
                Cell::info(section),
                Cell::plain(k.as_str()),
                Cell::plain(v.as_str()),
            ]);
        }
    }
    for (backend, map) in &doc.driver_overrides {
        let sec = format!("driver_overrides.{backend}");
        for (k, v) in map {
            kv_rows.push(vec![
                Cell::info(sec.as_str()),
                Cell::plain(k.as_str()),
                Cell::plain(v.as_str()),
            ]);
        }
    }

    let tsv_rows: Vec<Vec<Cell>> = game_tsv
        .iter()
        .map(|(k, v)| vec![Cell::plain(k.as_str()), Cell::plain(v.as_str())])
        .collect();

    let mut blocks = vec![
        Block::header_with_badge(
            "Runtime Profile",
            Some(project_dir.to_string()),
            if doc.present { "CONFIGURED" } else { "DEFAULT" },
            if doc.present { Tone::Ok } else { Tone::Muted },
        ),
        Block::Fields(fields),
    ];
    if !kv_rows.is_empty() {
        blocks.push(Block::section("Policies & Overrides"));
        blocks.push(Block::Table {
            columns: vec![
                Column::new("Section"),
                Column::new("Key"),
                Column::new("Value"),
            ],
            rows: kv_rows,
            empty_message: None,
        });
    }
    if !tsv_rows.is_empty() {
        blocks.push(Block::section("profile/game.tsv"));
        blocks.push(Block::Table {
            columns: vec![Column::new("Key"), Column::new("Value")],
            rows: tsv_rows,
            empty_message: None,
        });
    }
    print_blocks(&blocks, &eff);
    exit_code(EXIT_OK)
}

fn handle_profile_set(args: &[&str], out: &OutputContext) -> ExitCode {
    let mut positionals: Vec<&str> = Vec::new();
    let mut local_json = false;
    for &arg in args {
        if arg == "--json" {
            local_json = true;
        } else if arg.starts_with('-') && positionals.len() < 2 {
            return fail_usage(
                "profile set",
                &format!("unexpected argument {arg:?}"),
                None,
                out,
            );
        } else {
            positionals.push(arg);
        }
    }
    let eff = effective_out(out, local_json);
    if positionals.len() != 3 {
        return fail_usage(
            "profile set",
            "expected <project-dir> <section.key> <value>",
            None,
            &eff,
        );
    }

    let project_dir = positionals[0];
    let key_path = positionals[1].trim();
    let value = positionals[2].trim();
    if key_path.is_empty() {
        return fail_usage("profile set", "key cannot be empty", None, &eff);
    }

    let proj_path = Path::new(project_dir);
    let mut doc = match load_runtime_profile(proj_path) {
        Ok(d) => d,
        Err(e) => return fail_runtime("profile set", &e.to_string(), None, &eff),
    };

    if let Err(msg) = apply_profile_key(&mut doc, key_path, value) {
        return fail_usage("profile set", &msg, None, &eff);
    }
    doc.present = true;

    let profile_dir = proj_path.join("profile");
    if let Err(e) = std::fs::create_dir_all(&profile_dir) {
        return fail_runtime("profile set", &e.to_string(), None, &eff);
    }

    let report = match save_runtime_profile(proj_path, &doc) {
        Ok(r) => r,
        Err(e) => return fail_runtime("profile set", &e.to_string(), None, &eff),
    };

    emit_runtime_save(&report, key_path, value, &eff);
    exit_code(EXIT_OK)
}

fn apply_profile_key(
    doc: &mut RuntimeConfigDoc,
    key_path: &str,
    value: &str,
) -> Result<(), String> {
    let clear_opt = value.is_empty() || value.eq_ignore_ascii_case("none");
    match key_path {
        "engine.family" | "engine_family" => {
            if !ENGINE_FAMILIES.contains(&value) {
                return Err(format!(
                    "invalid engine family {value:?} (expected one of: {})",
                    ENGINE_FAMILIES.join(", ")
                ));
            }
            doc.engine_family = value.to_string();
        }
        "engine.preset" | "engine_preset" => {
            doc.engine_preset = if clear_opt {
                None
            } else {
                Some(value.to_string())
            };
        }
        "metadata.arch" | "arch" => {
            doc.arch = if clear_opt {
                None
            } else {
                match value {
                    "32" | "arm32" | "aarch32" => Some(32),
                    "64" | "arm64" | "aarch64" => None,
                    other => {
                        return Err(format!(
                            "invalid metadata.arch {other:?} (expected 32 or 64)"
                        ));
                    }
                }
            };
        }
        "memory.mem_mode" | "mem_mode" => {
            if !clear_opt && !MEM_MODES.contains(&value) {
                return Err(format!(
                    "invalid mem_mode {value:?} (expected one of: {})",
                    MEM_MODES.join(", ")
                ));
            }
            doc.mem_mode = if clear_opt {
                None
            } else {
                Some(value.to_string())
            };
        }
        "memory.mem_reserve" | "mem_reserve" => {
            doc.mem_reserve = if clear_opt {
                None
            } else {
                Some(parse_u64_dec_or_hex(value, "mem_reserve")?)
            };
        }
        "memory.mem_alias" | "mem_alias" => {
            doc.mem_alias = if clear_opt {
                None
            } else {
                Some(parse_u64_dec_or_hex(value, "mem_alias")?)
            };
        }
        "memory.sys_resource" | "sys_resource" => {
            doc.sys_resource = if clear_opt {
                None
            } else {
                Some(parse_u64_dec_or_hex(value, "sys_resource")?)
            };
        }
        "memory.app_pool_bytes" | "app_pool_bytes" => {
            doc.app_pool_bytes = if clear_opt {
                None
            } else {
                Some(parse_u64_dec_or_hex(value, "app_pool_bytes")?)
            };
        }
        "memory.heap_size_bytes" | "heap_size_bytes" => {
            doc.heap_size_bytes = if clear_opt {
                None
            } else {
                Some(parse_u64_dec_or_hex(value, "heap_size_bytes")?)
            };
        }
        "memory.stack_size_kb" | "stack_size_kb" => {
            doc.stack_size_kb = if clear_opt {
                None
            } else {
                Some(
                    value
                        .parse::<u32>()
                        .map_err(|_| format!("invalid integer {value:?} for stack_size_kb"))?,
                )
            };
        }
        "policies.host.spin_budget_us" | "spin_budget_us" => {
            doc.spin_budget_us = if clear_opt {
                None
            } else {
                Some(
                    value
                        .parse::<u32>()
                        .map_err(|_| format!("invalid integer {value:?} for spin_budget_us"))?,
                )
            };
        }
        "abi.engine_baseline" | "targets.peanuts.engine_baseline" | "engine_baseline" => {
            doc.engine_baseline = if clear_opt {
                None
            } else {
                let n = value.parse::<u32>().map_err(|_| {
                    format!("invalid positive integer {value:?} for engine_baseline")
                })?;
                if n == 0 {
                    return Err("engine_baseline must be >= 1".to_string());
                }
                Some(n)
            };
        }
        _ => {
            if let Some(k) = key_path.strip_prefix("policies.gpu.") {
                set_map_entry(&mut doc.policies_gpu, k, value)?;
            } else if let Some(k) = key_path.strip_prefix("policies.nvn.") {
                set_map_entry(&mut doc.policies_nvn, k, value)?;
            } else if let Some(k) = key_path.strip_prefix("policies.host.") {
                set_map_entry(&mut doc.policies_host, k, value)?;
            } else if let Some(k) = key_path.strip_prefix("policies.power.") {
                set_map_entry(&mut doc.policies_power, k, value)?;
            } else if let Some(k) = key_path.strip_prefix("legacy_env.") {
                set_map_entry(&mut doc.legacy_env, k, value)?;
            } else if let Some(rest) = key_path.strip_prefix("driver_overrides.") {
                let Some((backend, k)) = rest.split_once('.') else {
                    return Err(format!(
                        "driver_overrides key must have form driver_overrides.<backend>.<key>, got {key_path:?}"
                    ));
                };
                if backend.trim().is_empty() || k.trim().is_empty() {
                    return Err(format!("invalid key {key_path:?}"));
                }
                let map = doc
                    .driver_overrides
                    .entry(backend.trim().to_string())
                    .or_default();
                set_map_entry(map, k, value)?;
            } else {
                return Err(format!(
                    "unknown profile key {key_path:?} (expected engine.*, memory.*, policies.<gpu|nvn|host|power>.*, driver_overrides.<backend>.*, legacy_env.*, or engine_baseline)"
                ));
            }
        }
    }
    Ok(())
}

fn parse_u64_dec_or_hex(raw: &str, field: &str) -> Result<u64, String> {
    let s = raw.trim();
    if let Some(h) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        u64::from_str_radix(h, 16).map_err(|_| format!("invalid hex integer {raw:?} for {field}"))
    } else {
        s.parse::<u64>()
            .map_err(|_| format!("invalid integer {raw:?} for {field}"))
    }
}

fn set_map_entry(map: &mut BTreeMap<String, String>, key: &str, value: &str) -> Result<(), String> {
    let k = key.trim();
    if k.is_empty() {
        return Err("key name cannot be empty".to_string());
    }
    if value.is_empty() {
        map.remove(k);
    } else {
        map.insert(k.to_string(), value.to_string());
    }
    Ok(())
}

fn emit_runtime_save(rep: &RuntimeSaveReport, key: &str, value: &str, out: &OutputContext) {
    if out.is_machine() {
        if let Ok(val) = serde_json::to_value(rep) {
            print_json_value(&val, out);
        }
    } else {
        let fields = vec![
            (
                "Runtime File".to_string(),
                Cell::plain(rep.runtime_path.as_str()),
            ),
            ("Key".to_string(), Cell::accent(key)),
            ("Value".to_string(), Cell::ok(value)),
            (
                "Manifest".to_string(),
                Cell::plain(rep.manifest_path.as_str()),
            ),
            (
                "Manifest Updated".to_string(),
                Cell::plain(if rep.manifest_updated { "yes" } else { "no" }),
            ),
        ];
        print_blocks(
            &[
                Block::header_with_badge("Profile Updated", None, "SAVED", Tone::Ok),
                Block::Fields(fields),
            ],
            out,
        );
    }
}

fn handle_profile_compile(args: &[&str], out: &OutputContext) -> ExitCode {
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
                    "profile compile",
                    &format!("{arg} requires <profile.bin>"),
                    None,
                    out,
                );
            };
            output_path = Some(val);
            i += 2;
        } else if arg.starts_with('-') || project_dir.is_some() {
            return fail_usage(
                "profile compile",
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
        return fail_usage("profile compile", "missing <project-dir>", None, &eff);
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
        Err(e) => fail_runtime("profile compile", &e.to_string(), None, &eff),
    }
}

fn render_compile_profile(rep: &CompileProfileReport, out: &OutputContext) {
    let mut fields = vec![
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
    if !rep.ok {
        fields.insert(0, ("Status".to_string(), Cell::err("failed")));
    }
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
