//! Command-line and local MCP server entrypoint for Mistel.

#![deny(unsafe_code)]

mod mcp;

use std::io;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use mistel_core::agent::{call_tool, AgentContext};
use mistel_core::content_patch::{
    apply_content_recipes, ContentApplyReport, ContentListReport, ContentMergeReport, MergeOptions,
};
use mistel_core::display_plan::DisplayPlanReport;
use mistel_core::dump::DumpReport;
use mistel_core::kit_export::KitExportReport;
use mistel_core::kit_verify::{KitDiffReport, KitVerifyReport};
use mistel_core::lab::{LabDiscoveryReport, LabPullReport, LabPushReport, SmokeReport};
use mistel_core::profile_edit::PatchesCheckReport;
use mistel_core::project::ProjectInitReport;
use mistel_core::recomp::{
    ConnectEngineOptions, ConnectEngineReport, EngineDescriptor, RecompBuildImporterReport,
    RecompDiagnoseReport, RecompDoctorReport, RecompGuideReport, RecompIngestReport,
    RecompPackReport, RecompPortUpdateReport, RecompProbeReport, RecompSurveyReport,
};
use mistel_core::targets::{TargetInfo, UniversalExportReport, UniversalVerifyReport};
use serde_json::{json, Value};

const USAGE: &str = "\
mistel-cli: command-line and local MCP server for Mistel

Usage:
  mistel-cli init <dump-dir> -o <project-dir> [--name <name>] [--targets peanuts,mnmf] [--force] [--json]
  mistel-cli targets list [--json]
  mistel-cli export --target <peanuts|mnmf> <project-dir> -o <out> [--dry-run] [--json]
  mistel-cli export peanuts <project-dir> -o <out.pnk> [--dry-run] [--json]
  mistel-cli verify <file> [--dump <dir>] [--trust <file>] [--json]
  mistel-cli verify-kit <file.pnk> [--dump <dir>] [--trust <file>] [--json]
  mistel-cli diff-kit <old.pnk> <new.pnk> [--json]
  mistel-cli dump inspect <dir> [--json]
  mistel-cli lab targets [--json]
  mistel-cli lab push <artifact> --target <id> [--dry-run] [--json]
  mistel-cli lab pull-seeds --target <id> --title <title_id> --out <dir> [--dry-run] [--json]
  mistel-cli lab smoke --target <id> --title <title_id> [--aspect 16:9,20:9] [--seconds 20] [--out <dir>] [--dry-run] [--json]
  mistel-cli check <file.mncf> [--json]
  mistel-cli display plan <screen.toml> --aspect <ratio> [--mode handheld|docked] [--insets l,t,r,b] [--panes <panes.json>] [--blyt <file.bflyt|file.szs!layout.bflyt>] [--json]
  mistel-cli content list <file> [--inner <member>] [--json]
  mistel-cli content preview --target <orig-file> --recipe <r1.toml> [--recipe <r2.toml> ...] [--feature <name> ...] [--locale <lang>] [--json]
  mistel-cli content apply --input <orig-file> --output <overlay-out> --recipe <r1.toml> [--recipe <r2.toml> ...] [--feature <name> ...] [--locale <lang>] [--json]
  mistel-cli check-patches <project-dir> [--dump <dir>] [--json]
  mistel-cli recomp engines [--json]
  mistel-cli recomp connect-engine [engine_id] [--local <dir>] [--url <url>] [--branch <branch>] [--dir <target>] [--no-activate] [--dry-run] [--json]
  mistel-cli recomp doctor [--repo <dir>] [--keys <file>] [--firmware <path>] [--python <bin>] [--importer <bin>] [--json]
  mistel-cli recomp build-importer [--build-dir <dir>] [--dry-run] [--repo <dir>] [--json]
  mistel-cli recomp probe <input>... [--repo <dir>] [--keys <file>] [--importer <bin>] [--json]
  mistel-cli recomp ingest <input>... -o <work-dir> [--title <tid>] [--fonts] [--dry-run] [--repo <dir>] [--keys <file>] [--firmware <path>] [--importer <bin>] [--json]
  mistel-cli recomp survey <work-or-exefs-dir> [--ref <exefs-dir>] [--dry-run] [--repo <dir>] [--python <bin>] [--json]
  mistel-cli recomp pack <input>... [--nup <file>] [--update <ver>] [--any-version] [--code-only] [--dry-run] [--repo <dir>] [--keys <file>] [--python <bin>] [--importer <bin>] [--json]
  mistel-cli recomp port-update --old <exefs-dir> --new <exefs-dir> --project <dir> [--version <ver>] [--dry-run] [--repo <dir>] [--python <bin>] [--json]
  mistel-cli recomp diagnose <log> [--logcat <file>] [--exit <file>] [--tail <N>] [--repo <dir>] [--python <bin>] [--json]
  mistel-cli recomp next [<project-dir>] [--work <work-dir>] [--repo <dir>] [--keys <file>] [--firmware <path>] [--json]
  mistel-cli mcp
  mistel-cli --help
  mistel-cli --version";

fn apply_recomp_env_flag(
    rest: &[&str],
    idx: &mut usize,
    params: &mut serde_json::Map<String, Value>,
    cmd: &str,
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
        eprintln!("mistel-cli recomp {cmd}: {arg} requires a value");
        return Some(false);
    }
    params.insert(key.to_string(), json!(rest[*idx + 1]));
    *idx += 2;
    Some(true)
}

fn run_recomp(ctx: &AgentContext, args: &[&str]) -> ExitCode {
    let Some((&sub, rest)) = args.split_first() else {
        eprintln!(
            "mistel-cli recomp: missing subcommand (engines|connect-engine|doctor|build-importer|probe|ingest|survey|pack|port-update|diagnose|next)"
        );
        return ExitCode::from(2);
    };
    let mut params = serde_json::Map::new();
    let mut as_json = false;
    match sub {
        "engines" => {
            let mut i = 0;
            while i < rest.len() {
                let arg = rest[i];
                if arg == "--json" {
                    as_json = true;
                    i += 1;
                } else if let Some(ok) = apply_recomp_env_flag(rest, &mut i, &mut params, sub) {
                    if !ok {
                        return ExitCode::from(2);
                    }
                } else {
                    eprintln!("mistel-cli recomp engines: unexpected argument {arg:?}");
                    return ExitCode::from(2);
                }
            }
            match call_tool(ctx, "recomp.engines", Value::Object(params)) {
                Ok(val) => {
                    if as_json {
                        print_json(&val);
                    } else if let Ok(list) = serde_json::from_value::<Vec<EngineDescriptor>>(val) {
                        for e in &list {
                            let state = if e.active && e.connected {
                                "active+connected"
                            } else if e.connected {
                                "connected"
                            } else if e.active {
                                "active"
                            } else {
                                &e.status
                            };
                            println!(
                                "  [{}] {} ({}) - {} {}",
                                state,
                                e.id,
                                e.name,
                                e.local_path.as_deref().unwrap_or("not configured"),
                                e.official_repo
                                    .as_deref()
                                    .map(|u| format!("({u})"))
                                    .unwrap_or_default()
                            );
                        }
                    }
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    eprintln!("mistel-cli recomp engines: {e}");
                    ExitCode::from(1)
                }
            }
        }
        "connect-engine" => {
            let mut engine_id: Option<&str> = None;
            let mut local_path: Option<&str> = None;
            let mut repo_url: Option<&str> = None;
            let mut branch: Option<&str> = None;
            let mut target_dir: Option<&str> = None;
            let mut set_active = true;
            let mut dry_run = false;
            let mut i = 0;
            while i < rest.len() {
                let arg = rest[i];
                if arg == "--json" {
                    as_json = true;
                    i += 1;
                } else if arg == "--dry-run" {
                    dry_run = true;
                    i += 1;
                } else if arg == "--no-activate" {
                    set_active = false;
                    i += 1;
                } else if arg == "--local" {
                    if i + 1 >= rest.len() {
                        eprintln!("mistel-cli recomp connect-engine: --local requires <dir>");
                        return ExitCode::from(2);
                    }
                    local_path = Some(rest[i + 1]);
                    i += 2;
                } else if arg == "--url" {
                    if i + 1 >= rest.len() {
                        eprintln!("mistel-cli recomp connect-engine: --url requires <url>");
                        return ExitCode::from(2);
                    }
                    repo_url = Some(rest[i + 1]);
                    i += 2;
                } else if arg == "--branch" {
                    if i + 1 >= rest.len() {
                        eprintln!("mistel-cli recomp connect-engine: --branch requires <branch>");
                        return ExitCode::from(2);
                    }
                    branch = Some(rest[i + 1]);
                    i += 2;
                } else if arg == "--dir" {
                    if i + 1 >= rest.len() {
                        eprintln!("mistel-cli recomp connect-engine: --dir requires <target>");
                        return ExitCode::from(2);
                    }
                    target_dir = Some(rest[i + 1]);
                    i += 2;
                } else if arg.starts_with('-') || engine_id.is_some() {
                    eprintln!("mistel-cli recomp connect-engine: unexpected argument {arg:?}");
                    return ExitCode::from(2);
                } else {
                    engine_id = Some(arg);
                    i += 1;
                }
            }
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
                    if as_json {
                        print_json(&val);
                    } else if let Ok(rep) = serde_json::from_value::<ConnectEngineReport>(val) {
                        println!(
                            "recomp connect-engine: {} action={} dry_run={} path={}",
                            rep.engine_id, rep.action, rep.dry_run, rep.repo_path
                        );
                    }
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    eprintln!("mistel-cli recomp connect-engine: {e}");
                    ExitCode::from(1)
                }
            }
        }
        "doctor" => {
            let mut i = 0;
            while i < rest.len() {
                let arg = rest[i];
                if arg == "--json" {
                    as_json = true;
                    i += 1;
                } else if let Some(ok) = apply_recomp_env_flag(rest, &mut i, &mut params, sub) {
                    if !ok {
                        return ExitCode::from(2);
                    }
                } else {
                    eprintln!("mistel-cli recomp doctor: unexpected argument {arg:?}");
                    return ExitCode::from(2);
                }
            }
            match call_tool(ctx, "recomp.doctor", Value::Object(params)) {
                Ok(val) => {
                    if as_json {
                        print_json(&val);
                    } else if let Ok(rep) = serde_json::from_value::<RecompDoctorReport>(val) {
                        println!(
                            "recomp doctor: ingest={} survey={} pack={} diagnose={} title_keys={}",
                            rep.ready_for_ingest,
                            rep.ready_for_survey,
                            rep.ready_for_pack,
                            rep.ready_for_diagnose,
                            rep.has_title_keys_beside
                        );
                        for item in &rep.items {
                            println!(
                                "  [{}] {}: {}",
                                if item.ok { "ok" } else { "missing" },
                                item.id,
                                item.detail
                            );
                        }
                    }
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    eprintln!("mistel-cli recomp doctor: {e}");
                    ExitCode::from(1)
                }
            }
        }
        "build-importer" => {
            let mut i = 0;
            while i < rest.len() {
                let arg = rest[i];
                if arg == "--json" {
                    as_json = true;
                    i += 1;
                } else if arg == "--dry-run" {
                    params.insert("dry_run".into(), json!(true));
                    i += 1;
                } else if arg == "--build-dir" {
                    if i + 1 >= rest.len() {
                        eprintln!("mistel-cli recomp build-importer: --build-dir requires <dir>");
                        return ExitCode::from(2);
                    }
                    params.insert("build_dir".into(), json!(rest[i + 1]));
                    i += 2;
                } else if let Some(ok) = apply_recomp_env_flag(rest, &mut i, &mut params, sub) {
                    if !ok {
                        return ExitCode::from(2);
                    }
                } else {
                    eprintln!("mistel-cli recomp build-importer: unexpected argument {arg:?}");
                    return ExitCode::from(2);
                }
            }
            match call_tool(ctx, "recomp.build_importer", Value::Object(params)) {
                Ok(val) => {
                    if as_json {
                        print_json(&val);
                    } else if let Ok(rep) = serde_json::from_value::<RecompBuildImporterReport>(val)
                    {
                        println!(
                            "recomp build-importer: ok={} dry_run={} generator={:?} build_dir={} binary={:?}",
                            rep.ok, rep.dry_run, rep.generator, rep.build_dir, rep.binary_path
                        );
                        for cmd in &rep.planned_commands {
                            println!("  cmd: {cmd}");
                        }
                        for w in &rep.warnings {
                            println!("  warning: {w}");
                        }
                    }
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    eprintln!("mistel-cli recomp build-importer: {e}");
                    ExitCode::from(1)
                }
            }
        }
        "probe" => {
            let mut inputs: Vec<String> = Vec::new();
            let mut i = 0;
            while i < rest.len() {
                let arg = rest[i];
                if arg == "--json" {
                    as_json = true;
                    i += 1;
                } else if let Some(ok) = apply_recomp_env_flag(rest, &mut i, &mut params, sub) {
                    if !ok {
                        return ExitCode::from(2);
                    }
                } else if arg.starts_with('-') {
                    eprintln!("mistel-cli recomp probe: unexpected argument {arg:?}");
                    return ExitCode::from(2);
                } else {
                    inputs.push(arg.to_string());
                    i += 1;
                }
            }
            if inputs.is_empty() {
                eprintln!("mistel-cli recomp probe: missing <input>...");
                return ExitCode::from(2);
            }
            params.insert("inputs".into(), json!(inputs));
            match call_tool(ctx, "recomp.probe", Value::Object(params)) {
                Ok(val) => {
                    let ok = val.get("ok").and_then(Value::as_bool).unwrap_or(false);
                    if as_json {
                        print_json(&val);
                    } else if let Ok(rep) = serde_json::from_value::<RecompProbeReport>(val) {
                        println!(
                            "recomp probe: {} entry(ies) across {} group(s)",
                            rep.total_entries,
                            rep.groups.len()
                        );
                        for g in &rep.groups {
                            println!(
                                "  {} {} base={} latest_update={:?} dlc={}",
                                g.app_id, g.name, g.has_base, g.latest_update_version, g.dlc_count
                            );
                        }
                    }
                    if ok {
                        ExitCode::SUCCESS
                    } else {
                        ExitCode::from(1)
                    }
                }
                Err(e) => {
                    eprintln!("mistel-cli recomp probe: {e}");
                    ExitCode::from(1)
                }
            }
        }
        "ingest" => {
            let mut inputs: Vec<String> = Vec::new();
            let mut out_dir: Option<&str> = None;
            let mut i = 0;
            while i < rest.len() {
                let arg = rest[i];
                if arg == "--json" {
                    as_json = true;
                    i += 1;
                } else if arg == "--fonts" {
                    params.insert("extract_firmware_fonts".into(), json!(true));
                    i += 1;
                } else if arg == "--dry-run" {
                    params.insert("dry_run".into(), json!(true));
                    i += 1;
                } else if arg == "-o" || arg == "--out" {
                    if i + 1 >= rest.len() {
                        eprintln!("mistel-cli recomp ingest: {arg} requires <work-dir>");
                        return ExitCode::from(2);
                    }
                    out_dir = Some(rest[i + 1]);
                    i += 2;
                } else if arg == "--title" {
                    if i + 1 >= rest.len() {
                        eprintln!("mistel-cli recomp ingest: --title requires <tid>");
                        return ExitCode::from(2);
                    }
                    params.insert("base_title_id".into(), json!(rest[i + 1]));
                    i += 2;
                } else if let Some(ok) = apply_recomp_env_flag(rest, &mut i, &mut params, sub) {
                    if !ok {
                        return ExitCode::from(2);
                    }
                } else if arg.starts_with('-') {
                    eprintln!("mistel-cli recomp ingest: unexpected argument {arg:?}");
                    return ExitCode::from(2);
                } else {
                    inputs.push(arg.to_string());
                    i += 1;
                }
            }
            let Some(out_dir) = out_dir else {
                eprintln!("mistel-cli recomp ingest: missing -o <work-dir>");
                return ExitCode::from(2);
            };
            if inputs.is_empty() {
                eprintln!("mistel-cli recomp ingest: missing <input>...");
                return ExitCode::from(2);
            }
            params.insert("inputs".into(), json!(inputs));
            params.insert("out_dir".into(), json!(out_dir));
            match call_tool(ctx, "recomp.ingest", Value::Object(params)) {
                Ok(val) => {
                    if as_json {
                        print_json(&val);
                    } else if let Ok(rep) = serde_json::from_value::<RecompIngestReport>(val) {
                        println!(
                            "recomp ingest: ok={} dry_run={} title={:?} nup={} exefs={} modules={:?}",
                            rep.ok, rep.dry_run, rep.base_title_id, rep.nup_path, rep.exefs_dir, rep.extracted_modules
                        );
                    }
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    eprintln!("mistel-cli recomp ingest: {e}");
                    ExitCode::from(1)
                }
            }
        }
        "survey" => {
            let mut work_dir: Option<&str> = None;
            let mut i = 0;
            while i < rest.len() {
                let arg = rest[i];
                if arg == "--json" {
                    as_json = true;
                    i += 1;
                } else if arg == "--dry-run" {
                    params.insert("dry_run".into(), json!(true));
                    i += 1;
                } else if arg == "--ref" {
                    if i + 1 >= rest.len() {
                        eprintln!("mistel-cli recomp survey: --ref requires <exefs-dir>");
                        return ExitCode::from(2);
                    }
                    params.insert("reference_exefs_dir".into(), json!(rest[i + 1]));
                    i += 2;
                } else if let Some(ok) = apply_recomp_env_flag(rest, &mut i, &mut params, sub) {
                    if !ok {
                        return ExitCode::from(2);
                    }
                } else if arg.starts_with('-') || work_dir.is_some() {
                    eprintln!("mistel-cli recomp survey: unexpected argument {arg:?}");
                    return ExitCode::from(2);
                } else {
                    work_dir = Some(arg);
                    i += 1;
                }
            }
            let Some(work_dir) = work_dir else {
                eprintln!("mistel-cli recomp survey: missing <work-or-exefs-dir>");
                return ExitCode::from(2);
            };
            params.insert("work_dir".into(), json!(work_dir));
            match call_tool(ctx, "recomp.survey", Value::Object(params)) {
                Ok(val) => {
                    if as_json {
                        print_json(&val);
                    } else if let Ok(rep) = serde_json::from_value::<RecompSurveyReport>(val) {
                        println!(
                            "recomp survey: exefs={} checklist={}",
                            rep.exefs_dir,
                            rep.checklist.len()
                        );
                        for item in &rep.checklist {
                            println!("  [{}] {}: {}", item.status, item.area, item.summary);
                        }
                    }
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    eprintln!("mistel-cli recomp survey: {e}");
                    ExitCode::from(1)
                }
            }
        }
        "pack" => {
            let mut inputs: Vec<String> = Vec::new();
            let mut i = 0;
            while i < rest.len() {
                let arg = rest[i];
                if arg == "--json" {
                    as_json = true;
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
                    if i + 1 >= rest.len() {
                        eprintln!("mistel-cli recomp pack: --nup requires <file>");
                        return ExitCode::from(2);
                    }
                    params.insert("nup_out".into(), json!(rest[i + 1]));
                    i += 2;
                } else if arg == "--update" {
                    if i + 1 >= rest.len() {
                        eprintln!("mistel-cli recomp pack: --update requires <u32>");
                        return ExitCode::from(2);
                    }
                    let Ok(v) = rest[i + 1].parse::<u32>() else {
                        eprintln!("mistel-cli recomp pack: invalid --update integer");
                        return ExitCode::from(2);
                    };
                    params.insert("update_version".into(), json!(v));
                    i += 2;
                } else if let Some(ok) = apply_recomp_env_flag(rest, &mut i, &mut params, sub) {
                    if !ok {
                        return ExitCode::from(2);
                    }
                } else if arg.starts_with('-') {
                    eprintln!("mistel-cli recomp pack: unexpected argument {arg:?}");
                    return ExitCode::from(2);
                } else {
                    inputs.push(arg.to_string());
                    i += 1;
                }
            }
            if inputs.is_empty() {
                eprintln!("mistel-cli recomp pack: missing <input>...");
                return ExitCode::from(2);
            }
            params.insert("inputs".into(), json!(inputs));
            match call_tool(ctx, "recomp.pack", Value::Object(params)) {
                Ok(val) => {
                    let ok = val.get("ok").and_then(Value::as_bool).unwrap_or(false);
                    if as_json {
                        print_json(&val);
                    } else if let Ok(rep) = serde_json::from_value::<RecompPackReport>(val) {
                        println!(
                            "recomp pack: ok={} exit={} pack={:?}",
                            rep.ok, rep.exit_code, rep.pack_path
                        );
                        for line in &rep.red_lines {
                            println!("  [RED] {line}");
                        }
                    }
                    if ok {
                        ExitCode::SUCCESS
                    } else {
                        ExitCode::from(1)
                    }
                }
                Err(e) => {
                    eprintln!("mistel-cli recomp pack: {e}");
                    ExitCode::from(1)
                }
            }
        }
        "port-update" => {
            let mut old_dir: Option<&str> = None;
            let mut new_dir: Option<&str> = None;
            let mut project_dir: Option<&str> = None;
            let mut i = 0;
            while i < rest.len() {
                let arg = rest[i];
                if arg == "--json" {
                    as_json = true;
                    i += 1;
                } else if arg == "--dry-run" {
                    params.insert("dry_run".into(), json!(true));
                    i += 1;
                } else if arg == "--old" {
                    if i + 1 >= rest.len() {
                        eprintln!("mistel-cli recomp port-update: --old requires <exefs-dir>");
                        return ExitCode::from(2);
                    }
                    old_dir = Some(rest[i + 1]);
                    i += 2;
                } else if arg == "--new" {
                    if i + 1 >= rest.len() {
                        eprintln!("mistel-cli recomp port-update: --new requires <exefs-dir>");
                        return ExitCode::from(2);
                    }
                    new_dir = Some(rest[i + 1]);
                    i += 2;
                } else if arg == "--project" {
                    if i + 1 >= rest.len() {
                        eprintln!("mistel-cli recomp port-update: --project requires <dir>");
                        return ExitCode::from(2);
                    }
                    project_dir = Some(rest[i + 1]);
                    i += 2;
                } else if arg == "--version" {
                    if i + 1 >= rest.len() {
                        eprintln!("mistel-cli recomp port-update: --version requires <ver>");
                        return ExitCode::from(2);
                    }
                    params.insert("version_label".into(), json!(rest[i + 1]));
                    i += 2;
                } else if let Some(ok) = apply_recomp_env_flag(rest, &mut i, &mut params, sub) {
                    if !ok {
                        return ExitCode::from(2);
                    }
                } else {
                    eprintln!("mistel-cli recomp port-update: unexpected argument {arg:?}");
                    return ExitCode::from(2);
                }
            }
            let (Some(old_d), Some(new_d), Some(proj_d)) = (old_dir, new_dir, project_dir) else {
                eprintln!(
                    "mistel-cli recomp port-update: --old <exefs-dir>, --new <exefs-dir>, and --project <dir> are required"
                );
                return ExitCode::from(2);
            };
            params.insert("old_exefs_dir".into(), json!(old_d));
            params.insert("new_exefs_dir".into(), json!(new_d));
            params.insert("project_dir".into(), json!(proj_d));
            match call_tool(ctx, "recomp.port_update", Value::Object(params)) {
                Ok(val) => {
                    if as_json {
                        print_json(&val);
                    } else if let Ok(rep) = serde_json::from_value::<RecompPortUpdateReport>(val) {
                        println!(
                            "recomp port-update: old={:?} new={:?} ported={} checks_ok={} checks_failed={}",
                            rep.old_build_id_16,
                            rep.new_build_id_16,
                            rep.ported_items.len(),
                            rep.patches_after.matched_count,
                            rep.patches_after.failed_count
                        );
                        for item in &rep.ported_items {
                            println!(
                                "  [{}] {} ({}) 0x{:X} -> {} ({})",
                                item.method,
                                item.id,
                                item.kind,
                                item.old_offset,
                                item.new_offset
                                    .map(|o| format!("0x{o:X}"))
                                    .unwrap_or_else(|| "-".into()),
                                item.detail
                            );
                        }
                        println!("{}", rep.build_toml_snippet.trim_end());
                    }
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    eprintln!("mistel-cli recomp port-update: {e}");
                    ExitCode::from(1)
                }
            }
        }
        "diagnose" => {
            let mut log_path: Option<&str> = None;
            let mut i = 0;
            while i < rest.len() {
                let arg = rest[i];
                if arg == "--json" {
                    as_json = true;
                    i += 1;
                } else if arg == "--logcat" {
                    if i + 1 >= rest.len() {
                        eprintln!("mistel-cli recomp diagnose: --logcat requires <file>");
                        return ExitCode::from(2);
                    }
                    params.insert("logcat_path".into(), json!(rest[i + 1]));
                    i += 2;
                } else if arg == "--exit" {
                    if i + 1 >= rest.len() {
                        eprintln!("mistel-cli recomp diagnose: --exit requires <file>");
                        return ExitCode::from(2);
                    }
                    params.insert("exit_info_path".into(), json!(rest[i + 1]));
                    i += 2;
                } else if arg == "--tail" {
                    if i + 1 >= rest.len() {
                        eprintln!("mistel-cli recomp diagnose: --tail requires <N>");
                        return ExitCode::from(2);
                    }
                    let Ok(n) = rest[i + 1].parse::<u32>() else {
                        eprintln!("mistel-cli recomp diagnose: invalid --tail integer");
                        return ExitCode::from(2);
                    };
                    params.insert("tail_lines".into(), json!(n));
                    i += 2;
                } else if let Some(ok) = apply_recomp_env_flag(rest, &mut i, &mut params, sub) {
                    if !ok {
                        return ExitCode::from(2);
                    }
                } else if arg.starts_with('-') || log_path.is_some() {
                    eprintln!("mistel-cli recomp diagnose: unexpected argument {arg:?}");
                    return ExitCode::from(2);
                } else {
                    log_path = Some(arg);
                    i += 1;
                }
            }
            let Some(log_path) = log_path else {
                eprintln!("mistel-cli recomp diagnose: missing <log>");
                return ExitCode::from(2);
            };
            params.insert("log_path".into(), json!(log_path));
            match call_tool(ctx, "recomp.diagnose", Value::Object(params)) {
                Ok(val) => {
                    if as_json {
                        print_json(&val);
                    } else if let Ok(rep) = serde_json::from_value::<RecompDiagnoseReport>(val) {
                        println!(
                            "recomp diagnose: verdict={} ({}) stage={:?}",
                            rep.verdict_kind, rep.verdict_label, rep.stage_name
                        );
                        for act in &rep.recommended_actions {
                            println!("  [{}] {}: {}", act.area, act.action, act.reason);
                        }
                    }
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    eprintln!("mistel-cli recomp diagnose: {e}");
                    ExitCode::from(1)
                }
            }
        }
        "next" => {
            let mut project_dir: Option<&str> = None;
            let mut i = 0;
            while i < rest.len() {
                let arg = rest[i];
                if arg == "--json" {
                    as_json = true;
                    i += 1;
                } else if arg == "--work" {
                    if i + 1 >= rest.len() {
                        eprintln!("mistel-cli recomp next: --work requires <dir>");
                        return ExitCode::from(2);
                    }
                    params.insert("work_dir".into(), json!(rest[i + 1]));
                    i += 2;
                } else if let Some(ok) = apply_recomp_env_flag(rest, &mut i, &mut params, sub) {
                    if !ok {
                        return ExitCode::from(2);
                    }
                } else if arg.starts_with('-') || project_dir.is_some() {
                    eprintln!("mistel-cli recomp next: unexpected argument {arg:?}");
                    return ExitCode::from(2);
                } else {
                    project_dir = Some(arg);
                    i += 1;
                }
            }
            if let Some(p) = project_dir {
                params.insert("project_dir".into(), json!(p));
            }
            match call_tool(ctx, "recomp.next", Value::Object(params)) {
                Ok(val) => {
                    if as_json {
                        print_json(&val);
                    } else if let Ok(rep) = serde_json::from_value::<RecompGuideReport>(val) {
                        println!(
                            "current_stage: {} ({})",
                            rep.current_stage, rep.next_mcp_tool
                        );
                        println!("next_command: {}", rep.next_command);
                        for st in &rep.stages {
                            println!("  [{}] {} - {}", st.status, st.id, st.title);
                        }
                    }
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    eprintln!("mistel-cli recomp next: {e}");
                    ExitCode::from(1)
                }
            }
        }
        _ => {
            eprintln!("mistel-cli recomp: unknown subcommand {sub:?}");
            ExitCode::from(2)
        }
    }
}

fn print_json(value: &Value) {
    println!(
        "{}",
        serde_json::to_string_pretty(value).unwrap_or_else(|_| value.to_string())
    );
}

fn print_patches_check_text(report: &PatchesCheckReport) {
    println!(
        "patches: {} | valid: {} | ops: {} | raw_cuts: {}",
        if report.present { "present" } else { "missing" },
        if report.valid { "yes" } else { "no" },
        report.typed_op_count,
        report.raw_cut_count
    );
    if let Some(err) = &report.parse_error {
        println!("parse_error: {err}");
    }
    if report.dump_checked {
        println!(
            "dump_match: {} ok, {} failed",
            report.matched_count, report.failed_count
        );
    }
    for item in &report.items {
        let label = item.id.as_deref().unwrap_or(&item.op_name);
        println!(
            "  [{}] {} ({}) {} {}: {}",
            item.status, label, item.kind, item.module, item.site_desc, item.detail
        );
    }
}

fn print_dump_text(report: &DumpReport) {
    println!("path: {}", report.path.display());
    println!(
        "title_id: {}",
        report.title_id.as_deref().unwrap_or("unknown")
    );
    println!(
        "main_build_id: {}",
        report
            .main_build_id_16
            .as_deref()
            .or(report.main_build_id_short.as_deref())
            .unwrap_or("none")
    );
    println!("exefs_present: {}", report.exefs_present);
    for m in &report.modules {
        println!(
            "  module {}: {} bytes, nso={}, valid={}, uncompressed={}, build_id={}",
            m.name,
            m.size,
            m.is_nso,
            m.header_valid,
            m.uncompressed,
            m.build_id_16
                .as_deref()
                .or(m.build_id_short.as_deref())
                .unwrap_or("none")
        );
    }
    println!(
        "romfs: present={}, files={}, dirs={}, bytes={}",
        report.romfs.present,
        report.romfs.file_count,
        report.romfs.dir_count,
        report.romfs.total_bytes
    );
    if let Some(hint) = &report.romfs.engine_hint {
        println!("engine_hint: {hint}");
    }
    for w in &report.warnings {
        println!("warning: {w}");
    }
}

fn print_lab_text(report: &LabDiscoveryReport) {
    if report.targets.is_empty() {
        println!("no lab targets found");
    }
    for t in &report.targets {
        println!(
            "{} ({:?}, arch={}): usable={}{}",
            t.id,
            t.kind,
            t.arch,
            t.usable,
            t.reason
                .as_deref()
                .map(|r| format!(" [{r}]"))
                .unwrap_or_default()
        );
    }
    for d in &report.diagnostics {
        println!("note: {d}");
    }
}

fn print_lab_push_text(report: &LabPushReport) {
    println!("ok: {}", report.ok);
    println!(
        "target: {} ({:?}, pushed={}, dry_run={})",
        report.target_id, report.kind, report.pushed, report.dry_run
    );
    println!(
        "artifact: {} ({}, {} bytes, sha256={})",
        report.artifact_path, report.artifact_kind, report.bytes, report.sha256
    );
    println!("destination: {}", report.destination);
    println!(
        "save_isolation: {} ({})",
        report.save_isolation.env_var, report.save_isolation.strategy
    );
    println!("note: {}", report.note);
}

fn print_lab_pull_text(report: &LabPullReport) {
    println!("ok: {}", report.ok);
    println!(
        "target: {} ({:?}, title_id={}, dry_run={})",
        report.target_id, report.kind, report.title_id, report.dry_run
    );
    println!("out_dir: {}", report.out_dir);
    println!(
        "summary: pulled={}, skipped={}, total={}",
        report.pulled_count,
        report.skipped_count,
        report.files.len()
    );
    for f in &report.files {
        println!(
            "  {} [{}]: {} bytes (sha256={}) -> {}",
            f.name, f.status, f.bytes, f.sha256, f.local_path
        );
    }
    println!("note: {}", report.note);
}

fn print_project_init_text(report: &ProjectInitReport) {
    println!("ok: {}", report.ok);
    println!("project_dir: {}", report.project_dir.display());
    println!("manifest: {}", report.manifest_path.display());
    println!("title_id: {}", report.title_id);
    println!("targets: {}", report.targets.join(", "));
    if !report.builds.is_empty() {
        println!("builds: {}", report.builds.join(", "));
    }
    for f in &report.created_files {
        println!("  created {f}");
    }
    for w in &report.warnings {
        println!("warning: {w}");
    }
}

fn print_smoke_text(report: &SmokeReport) {
    println!("ok: {}", report.ok);
    println!(
        "target: {} (title_id={}, dry_run={}, save_isolated={}, env_restored={})",
        report.target_id,
        report.title_id,
        report.dry_run,
        report.save_isolated,
        report.env_restored
    );
    for r in &report.runs {
        println!(
            "  aspect {}: started={}, stopped={}, duration={}s, fps_avg={:?}, fps_p1={:?}, missing_shaders={}, errors={}",
            r.aspect,
            r.started,
            r.stopped,
            r.duration_secs,
            r.fps_avg,
            r.fps_p1,
            r.missing_shaders.len(),
            r.error_lines.len()
        );
        if let Some(png) = &r.screenshot_path {
            println!("    screenshot: {}", png.display());
        }
    }
    for w in &report.warnings {
        println!("warning: {w}");
    }
}

fn print_kit_text(report: &KitVerifyReport) {
    println!("ok: {}", report.ok);
    println!(
        "kit: {} ({}) v{}",
        report.identity.name.as_deref().unwrap_or("unnamed"),
        report.identity.title_id.as_deref().unwrap_or("no-title-id"),
        report.identity.version.as_deref().unwrap_or("unversioned")
    );
    println!(
        "container: {} bytes, {} entries, offset0={}, stored={}",
        report.container.archive_bytes,
        report.container.entry_count,
        report.container.kit_toml_offset_zero,
        report.container.kit_toml_stored
    );
    println!(
        "trust: tier={}, signature={}",
        report.trust_tier, report.signature.status
    );
    if report.compat.present {
        println!(
            "compat: status={}, confidence={}, reports={}, issues={}",
            report.compat.status.as_deref().unwrap_or("unknown"),
            report.compat.confidence.as_deref().unwrap_or("unknown"),
            report.compat.device_report_count,
            report.compat.known_issue_count
        );
    }
    if report.patches.present
        || report.patches.content_recipe_count > 0
        || report.patches.has_screen_config
    {
        println!(
            "patches: typed_ops={}, raw_cuts={}, anchors={}, content_recipes={}, screen_config={}",
            report.patches.typed_op_count,
            report.patches.raw_cut_count,
            report.patches.anchor_count,
            report.patches.content_recipe_count,
            report.patches.has_screen_config
        );
    }
    for m in &report.modules {
        println!("  module {}: {} ({} files)", m.name, m.status, m.file_count);
    }
    if let Some(dm) = &report.dump_match {
        println!(
            "dump_match: title_matches={:?}, build_version={}",
            dm.title_id_matches,
            dm.matched_build_version.as_deref().unwrap_or("none")
        );
    }
    if let Some(res) = &report.build_resolution {
        println!(
            "build_resolution: version={}, match={}, status={}, shaders={} ({} files)",
            res.version.as_deref().unwrap_or("unlisted"),
            res.match_kind,
            res.status,
            res.shader_mode,
            res.shader_files.len()
        );
    }
    for w in &report.warnings {
        println!("warning: {w}");
    }
    for e in &report.errors {
        println!("error: {e}");
    }
}

fn print_export_text(report: &KitExportReport) {
    println!("ok: {}", report.ok);
    println!("target: {}", report.target);
    println!("project: {}", report.project_dir);
    println!(
        "output: {} (written={}, dry_run={}, signed={})",
        report.output_path, report.written, report.dry_run, report.signed
    );
    println!(
        "archive: {} bytes, {} entries",
        report.archive_bytes, report.entry_count
    );
    for (name, digest) in &report.modules {
        println!(
            "  module {}: impact={}, files={}, sha256={}",
            name, digest.impact, digest.file_count, digest.sha256
        );
    }
}

fn print_targets_text(targets: &[TargetInfo]) {
    for t in targets {
        println!(
            "{} (.{}): export={}, verify={} - {}",
            t.id, t.extension, t.can_export, t.can_verify, t.description
        );
    }
}

fn print_universal_verify_text(report: &UniversalVerifyReport) {
    println!("ok: {}", report.ok);
    println!(
        "artifact: {} (target={})",
        report.artifact_kind, report.target_id
    );
    println!(
        "identity: {} ({}) v{}",
        report.identity.name.as_deref().unwrap_or("unnamed"),
        report.identity.title_id.as_deref().unwrap_or("no-title-id"),
        report.identity.version.as_deref().unwrap_or("unversioned")
    );
    println!("trust: {}", report.trust_tier);
    for w in &report.warnings {
        println!("warning: {w}");
    }
    for e in &report.errors {
        println!("error: {e}");
    }
}

fn print_universal_export_text(report: &UniversalExportReport) {
    println!("ok: {}", report.ok);
    println!(
        "target: {} (.{}, project_format={})",
        report.target_id, report.extension, report.project_format
    );
    println!("project: {}", report.project_dir);
    println!(
        "output: {} (written={}, dry_run={}, signed={})",
        report.output_path, report.written, report.dry_run, report.signed
    );
    println!(
        "archive: {} bytes, {} entries",
        report.archive_bytes, report.entry_count
    );
}

fn print_diff_text(report: &KitDiffReport) {
    println!("impact: {}", report.impact);
    println!(
        "version: {} -> {} (changed={}, metadata_changed={})",
        report.old_version, report.new_version, report.version_changed, report.metadata_changed
    );
    println!(
        "game: {} -> {} (same_game={})",
        report.old_title_id, report.new_title_id, report.same_game
    );
    if report.changes.is_empty() {
        println!("modules: no module content changes");
    } else {
        for ch in &report.changes {
            println!("  module {}: {} (impact={})", ch.module, ch.kind, ch.impact);
        }
    }
}

fn print_display_plan_text(report: &DisplayPlanReport) {
    println!(
        "target: {} -> {}x{} ({}, mode={}, align={})",
        report.target_spec,
        report.resolution.width,
        report.resolution.height,
        report.resolution.orientation,
        report.resolution.mode,
        report.resolution.align
    );
    println!(
        "aspect: requested={:.4}, effective={:.4}, actual={:.4}, clamped={}, fallback_16_9={}",
        report.resolution.requested_aspect,
        report.resolution.effective_aspect,
        report.resolution.actual_aspect,
        report.resolution.clamped,
        report.resolution.fallback_to_16_9
    );
    println!(
        "camera: fov={}, unconstrain={}, scale=({:.4}, {:.4}), movie={} ({} {:.1}x{:.1} @ {:.1},{:.1})",
        report.camera.fov_mode,
        report.camera.unconstrain_aspect,
        report.camera.aspect_scale_x,
        report.camera.aspect_scale_y,
        report.camera.movie.mode,
        report.camera.movie.fit_kind,
        report.camera.movie.pixels.w,
        report.camera.movie.pixels.h,
        report.camera.movie.pixels.x,
        report.camera.movie.pixels.y
    );
    if let Some(ui) = &report.ui {
        println!(
            "ui: mode={}, design={:.0}x{:.0}, live={:.1}x{:.1}, safe=({:.1},{:.1} {:.1}x{:.1})",
            ui.ui_mode,
            ui.design_width,
            ui.design_height,
            ui.live_width,
            ui.live_height,
            ui.safe_rect.x,
            ui.safe_rect.y,
            ui.safe_rect.w,
            ui.safe_rect.h
        );
        for p in &ui.panes {
            println!(
                "  pane {}: anchor={}, placed=({:.1},{:.1} {:.1}x{:.1}), delta=({:+.1},{:+.1}), clamped={}",
                p.id,
                p.anchor,
                p.placed.x,
                p.placed.y,
                p.placed.w,
                p.placed.h,
                p.delta_x,
                p.delta_y,
                p.safe_area_clamped
            );
        }
        for w in &ui.warnings {
            println!("ui_warning [{}]: {} ({})", w.pane_id, w.code, w.message);
        }
    }
    for w in &report.warnings {
        println!("warning: {w}");
    }
}

fn print_content_list_text(report: &ContentListReport) {
    println!("path: {}", report.path);
    if let Some(inner) = &report.inner_path {
        println!("inner: {inner}");
    }
    println!(
        "format: {} (yaz0={}, endian={}, entries={})",
        report.format,
        report.was_yaz0,
        report.endian.as_deref().unwrap_or("none"),
        report.entry_count
    );
    println!("sha256: {}", report.sha256);
    for m in &report.archive_members {
        println!("  member {}: {} bytes ({})", m.name, m.size, m.format);
    }
    for (k, v) in &report.entries {
        println!("  {k} = {v}");
    }
}

fn print_content_merge_text(report: &ContentMergeReport) {
    println!(
        "ok: {} (format={}, yaz0={}, changed={})",
        report.ok, report.format, report.was_yaz0, report.changed
    );
    println!("input_sha256: {}", report.input_sha256);
    println!("output_sha256: {}", report.output_sha256);
    for r in &report.applied_recipes {
        println!(
            "  applied {} [{}]: {} ({} entries)",
            r.id, r.layer, r.kind, r.entry_count
        );
    }
    for s in &report.skipped_recipes {
        println!(
            "  skipped {} [{}]: {} ({})",
            s.id, s.layer, s.reason, s.detail
        );
    }
    for d in &report.diffs {
        println!(
            "  diff {} [{}] {}: {:?} -> {:?}",
            d.target, d.recipe_id, d.key, d.before, d.after
        );
    }
    for c in &report.conflicts {
        println!(
            "  conflict {} key {:?}: {} overrides {} ({:?} -> {:?})",
            c.target, c.key, c.winner_recipe_id, c.loser_recipe_id, c.previous_value, c.new_value
        );
    }
    for w in &report.warnings {
        println!("warning: {w}");
    }
}

fn print_content_apply_text(report: &ContentApplyReport) {
    println!("input: {}", report.input_path);
    println!(
        "output: {} (written={}, bytes={})",
        report.output_path, report.written, report.output_bytes
    );
    print_content_merge_text(&report.merge);
}
fn run(args: &[String]) -> ExitCode {
    if args.is_empty() || args.iter().any(|a| a == "--help" || a == "-h") {
        println!("{USAGE}");
        return ExitCode::SUCCESS;
    }
    if args.len() == 1 && (args[0] == "--version" || args[0] == "-V") {
        println!("mistel-cli {}", env!("CARGO_PKG_VERSION"));
        return ExitCode::SUCCESS;
    }

    let ctx = AgentContext::default();

    match args
        .iter()
        .map(String::as_str)
        .collect::<Vec<_>>()
        .as_slice()
    {
        ["mcp"] => {
            let stdin = io::stdin();
            let stdout = io::stdout();
            if let Err(e) = mcp::serve_stdio(&ctx, stdin.lock(), stdout.lock()) {
                eprintln!("mistel-cli mcp: {e}");
                return ExitCode::from(1);
            }
            ExitCode::SUCCESS
        }
        ["init", rest @ ..] => {
            let mut dump_dir: Option<&str> = None;
            let mut output_dir: Option<&str> = None;
            let mut name: Option<&str> = None;
            let mut targets: Vec<String> = Vec::new();
            let mut force = false;
            let mut as_json = false;
            let mut i = 0;
            while i < rest.len() {
                let arg = rest[i];
                if arg == "--json" {
                    as_json = true;
                    i += 1;
                } else if arg == "--force" {
                    force = true;
                    i += 1;
                } else if arg == "-o" || arg == "--output" {
                    if i + 1 >= rest.len() {
                        eprintln!("mistel-cli init: {arg} requires <project-dir>");
                        return ExitCode::from(2);
                    }
                    output_dir = Some(rest[i + 1]);
                    i += 2;
                } else if arg == "--name" {
                    if i + 1 >= rest.len() {
                        eprintln!("mistel-cli init: --name requires <name>");
                        return ExitCode::from(2);
                    }
                    name = Some(rest[i + 1]);
                    i += 2;
                } else if arg == "--targets" {
                    if i + 1 >= rest.len() {
                        eprintln!("mistel-cli init: --targets requires <peanuts,mnmf>");
                        return ExitCode::from(2);
                    }
                    for part in rest[i + 1].split(',') {
                        let t = part.trim();
                        if !t.is_empty() {
                            targets.push(t.to_string());
                        }
                    }
                    i += 2;
                } else if arg.starts_with('-') || dump_dir.is_some() {
                    eprintln!("mistel-cli init: unexpected argument {arg:?}");
                    return ExitCode::from(2);
                } else {
                    dump_dir = Some(arg);
                    i += 1;
                }
            }
            let Some(dump_dir) = dump_dir else {
                eprintln!("mistel-cli init: missing <dump-dir>");
                return ExitCode::from(2);
            };
            let Some(output_dir) = output_dir else {
                eprintln!("mistel-cli init: missing -o <project-dir>");
                return ExitCode::from(2);
            };
            let mut params = serde_json::Map::new();
            params.insert("dump_dir".to_string(), json!(dump_dir));
            params.insert("output_dir".to_string(), json!(output_dir));
            if let Some(n) = name {
                params.insert("name".to_string(), json!(n));
            }
            if !targets.is_empty() {
                params.insert("targets".to_string(), json!(targets));
            }
            params.insert("force".to_string(), json!(force));
            match call_tool(&ctx, "project.init", Value::Object(params)) {
                Ok(val) => {
                    if as_json {
                        print_json(&val);
                    } else if let Ok(rep) = serde_json::from_value::<ProjectInitReport>(val) {
                        print_project_init_text(&rep);
                    }
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    eprintln!("mistel-cli init: {e}");
                    ExitCode::from(1)
                }
            }
        }
        ["dump", "inspect", rest @ ..] => {
            let mut dir: Option<&str> = None;
            let mut as_json = false;
            for &arg in rest {
                if arg == "--json" {
                    as_json = true;
                } else if arg.starts_with('-') || dir.is_some() {
                    eprintln!("mistel-cli dump inspect: unexpected argument {arg:?}");
                    return ExitCode::from(2);
                } else {
                    dir = Some(arg);
                }
            }
            let Some(dir) = dir else {
                eprintln!("mistel-cli dump inspect: missing <dir>");
                return ExitCode::from(2);
            };
            match call_tool(&ctx, "dump.inspect", json!({ "dir": dir })) {
                Ok(val) => {
                    if as_json {
                        print_json(&val);
                    } else if let Ok(rep) = serde_json::from_value::<DumpReport>(val) {
                        print_dump_text(&rep);
                    }
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    eprintln!("mistel-cli dump inspect: {e}");
                    ExitCode::from(1)
                }
            }
        }
        ["lab", "targets", rest @ ..] => {
            let mut as_json = false;
            for &arg in rest {
                if arg == "--json" {
                    as_json = true;
                } else {
                    eprintln!("mistel-cli lab targets: unexpected argument {arg:?}");
                    return ExitCode::from(2);
                }
            }
            match call_tool(&ctx, "lab.targets", json!({})) {
                Ok(val) => {
                    if as_json {
                        print_json(&val);
                    } else if let Ok(rep) = serde_json::from_value::<LabDiscoveryReport>(val) {
                        print_lab_text(&rep);
                    }
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    eprintln!("mistel-cli lab targets: {e}");
                    ExitCode::from(1)
                }
            }
        }
        ["lab", "push", rest @ ..] => {
            let mut artifact: Option<&str> = None;
            let mut target: Option<&str> = None;
            let mut dry_run = false;
            let mut as_json = false;
            let mut i = 0;
            while i < rest.len() {
                let arg = rest[i];
                if arg == "--json" {
                    as_json = true;
                    i += 1;
                } else if arg == "--dry-run" {
                    dry_run = true;
                    i += 1;
                } else if arg == "--target" || arg == "-t" {
                    if i + 1 >= rest.len() {
                        eprintln!("mistel-cli lab push: {arg} requires <id>");
                        return ExitCode::from(2);
                    }
                    target = Some(rest[i + 1]);
                    i += 2;
                } else if arg.starts_with('-') || artifact.is_some() {
                    eprintln!("mistel-cli lab push: unexpected argument {arg:?}");
                    return ExitCode::from(2);
                } else {
                    artifact = Some(arg);
                    i += 1;
                }
            }
            let Some(artifact) = artifact else {
                eprintln!("mistel-cli lab push: missing <artifact>");
                return ExitCode::from(2);
            };
            let Some(target) = target else {
                eprintln!("mistel-cli lab push: missing --target <id>");
                return ExitCode::from(2);
            };
            match call_tool(
                &ctx,
                "lab.push_artifact",
                json!({
                    "target": target,
                    "artifact": artifact,
                    "dry_run": dry_run
                }),
            ) {
                Ok(val) => {
                    if as_json {
                        print_json(&val);
                    } else if let Ok(rep) = serde_json::from_value::<LabPushReport>(val) {
                        print_lab_push_text(&rep);
                    }
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    eprintln!("mistel-cli lab push: {e}");
                    ExitCode::from(1)
                }
            }
        }
        ["lab", "pull-seeds", rest @ ..] => {
            let mut target: Option<&str> = None;
            let mut title_id: Option<&str> = None;
            let mut out_dir: Option<&str> = None;
            let mut dry_run = false;
            let mut as_json = false;
            let mut i = 0;
            while i < rest.len() {
                let arg = rest[i];
                if arg == "--json" {
                    as_json = true;
                    i += 1;
                } else if arg == "--dry-run" {
                    dry_run = true;
                    i += 1;
                } else if arg == "--target" || arg == "-t" {
                    if i + 1 >= rest.len() {
                        eprintln!("mistel-cli lab pull-seeds: {arg} requires <id>");
                        return ExitCode::from(2);
                    }
                    target = Some(rest[i + 1]);
                    i += 2;
                } else if arg == "--title" {
                    if i + 1 >= rest.len() {
                        eprintln!("mistel-cli lab pull-seeds: --title requires <title_id>");
                        return ExitCode::from(2);
                    }
                    title_id = Some(rest[i + 1]);
                    i += 2;
                } else if arg == "--out" || arg == "-o" {
                    if i + 1 >= rest.len() {
                        eprintln!("mistel-cli lab pull-seeds: {arg} requires <dir>");
                        return ExitCode::from(2);
                    }
                    out_dir = Some(rest[i + 1]);
                    i += 2;
                } else {
                    eprintln!("mistel-cli lab pull-seeds: unexpected argument {arg:?}");
                    return ExitCode::from(2);
                }
            }
            let Some(target) = target else {
                eprintln!("mistel-cli lab pull-seeds: missing --target <id>");
                return ExitCode::from(2);
            };
            let Some(title_id) = title_id else {
                eprintln!("mistel-cli lab pull-seeds: missing --title <title_id>");
                return ExitCode::from(2);
            };
            let Some(out_dir) = out_dir else {
                eprintln!("mistel-cli lab pull-seeds: missing --out <dir>");
                return ExitCode::from(2);
            };
            match call_tool(
                &ctx,
                "lab.pull_seeds",
                json!({
                    "target": target,
                    "title_id": title_id,
                    "out_dir": out_dir,
                    "dry_run": dry_run
                }),
            ) {
                Ok(val) => {
                    if as_json {
                        print_json(&val);
                    } else if let Ok(rep) = serde_json::from_value::<LabPullReport>(val) {
                        print_lab_pull_text(&rep);
                    }
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    eprintln!("mistel-cli lab pull-seeds: {e}");
                    ExitCode::from(1)
                }
            }
        }
        ["lab", "smoke", rest @ ..] => {
            let mut target: Option<&str> = None;
            let mut title_id: Option<&str> = None;
            let mut aspects: Vec<String> = Vec::new();
            let mut seconds: Option<u32> = None;
            let mut out_dir: Option<&str> = None;
            let mut dry_run = false;
            let mut as_json = false;
            let mut i = 0;
            while i < rest.len() {
                let arg = rest[i];
                if arg == "--json" {
                    as_json = true;
                    i += 1;
                } else if arg == "--dry-run" {
                    dry_run = true;
                    i += 1;
                } else if arg == "--target" || arg == "-t" {
                    if i + 1 >= rest.len() {
                        eprintln!("mistel-cli lab smoke: {arg} requires <id>");
                        return ExitCode::from(2);
                    }
                    target = Some(rest[i + 1]);
                    i += 2;
                } else if arg == "--title" {
                    if i + 1 >= rest.len() {
                        eprintln!("mistel-cli lab smoke: --title requires <title_id>");
                        return ExitCode::from(2);
                    }
                    title_id = Some(rest[i + 1]);
                    i += 2;
                } else if arg == "--aspect" || arg == "--aspects" {
                    if i + 1 >= rest.len() {
                        eprintln!("mistel-cli lab smoke: {arg} requires <ratio[,ratio...]>");
                        return ExitCode::from(2);
                    }
                    for part in rest[i + 1].split(',') {
                        let a = part.trim();
                        if !a.is_empty() {
                            aspects.push(a.to_string());
                        }
                    }
                    i += 2;
                } else if arg == "--seconds" {
                    if i + 1 >= rest.len() {
                        eprintln!("mistel-cli lab smoke: --seconds requires <n>");
                        return ExitCode::from(2);
                    }
                    match rest[i + 1].parse::<u32>() {
                        Ok(s) if s >= 1 => seconds = Some(s),
                        _ => {
                            eprintln!("mistel-cli lab smoke: --seconds must be a positive integer");
                            return ExitCode::from(2);
                        }
                    }
                    i += 2;
                } else if arg == "--out" || arg == "-o" {
                    if i + 1 >= rest.len() {
                        eprintln!("mistel-cli lab smoke: {arg} requires <dir>");
                        return ExitCode::from(2);
                    }
                    out_dir = Some(rest[i + 1]);
                    i += 2;
                } else {
                    eprintln!("mistel-cli lab smoke: unexpected argument {arg:?}");
                    return ExitCode::from(2);
                }
            }
            let Some(target) = target else {
                eprintln!("mistel-cli lab smoke: missing --target <id>");
                return ExitCode::from(2);
            };
            let Some(title_id) = title_id else {
                eprintln!("mistel-cli lab smoke: missing --title <title_id>");
                return ExitCode::from(2);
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
            if let Some(out) = out_dir {
                params.insert("out_dir".to_string(), json!(out));
            }
            params.insert("dry_run".to_string(), json!(dry_run));
            match call_tool(&ctx, "lab.run_smoke", Value::Object(params)) {
                Ok(val) => {
                    if as_json {
                        print_json(&val);
                    } else if let Ok(rep) = serde_json::from_value::<SmokeReport>(val) {
                        print_smoke_text(&rep);
                    }
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    eprintln!("mistel-cli lab smoke: {e}");
                    ExitCode::from(1)
                }
            }
        }
        ["check", rest @ ..] => {
            let mut file: Option<&str> = None;
            let mut as_json = false;
            for &arg in rest {
                if arg == "--json" {
                    as_json = true;
                } else if arg.starts_with('-') || file.is_some() {
                    eprintln!("mistel-cli check: unexpected argument {arg:?}");
                    return ExitCode::from(2);
                } else {
                    file = Some(arg);
                }
            }
            let Some(file) = file else {
                eprintln!("mistel-cli check: missing <file.mncf>");
                return ExitCode::from(2);
            };
            match call_tool(&ctx, "check.file", json!({ "path": file })) {
                Ok(val) => {
                    let ok = val.get("ok").and_then(Value::as_bool).unwrap_or(false);
                    if as_json {
                        print_json(&val);
                    } else if let Some(lines) = val.get("lines").and_then(Value::as_array) {
                        for line in lines.iter().filter_map(Value::as_str) {
                            println!("{line}");
                        }
                    }
                    if ok {
                        ExitCode::SUCCESS
                    } else {
                        ExitCode::from(1)
                    }
                }
                Err(e) => {
                    eprintln!("mistel-cli check: {e}");
                    ExitCode::from(1)
                }
            }
        }
        ["targets", "list", rest @ ..] => {
            let mut as_json = false;
            for &arg in rest {
                if arg == "--json" {
                    as_json = true;
                } else {
                    eprintln!("mistel-cli targets list: unexpected argument {arg:?}");
                    return ExitCode::from(2);
                }
            }
            match call_tool(&ctx, "targets.list", json!({})) {
                Ok(val) => {
                    if as_json {
                        print_json(&val);
                    } else if let Some(arr) = val.get("targets") {
                        if let Ok(list) = serde_json::from_value::<Vec<TargetInfo>>(arr.clone()) {
                            print_targets_text(&list);
                        }
                    }
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    eprintln!("mistel-cli targets list: {e}");
                    ExitCode::from(1)
                }
            }
        }
        ["verify", rest @ ..] => {
            let mut file: Option<&str> = None;
            let mut dump: Option<&str> = None;
            let mut trust: Option<&str> = None;
            let mut as_json = false;
            let mut i = 0;
            while i < rest.len() {
                let arg = rest[i];
                if arg == "--json" {
                    as_json = true;
                    i += 1;
                } else if arg == "--dump" {
                    if i + 1 >= rest.len() {
                        eprintln!("mistel-cli verify: --dump requires <dir>");
                        return ExitCode::from(2);
                    }
                    dump = Some(rest[i + 1]);
                    i += 2;
                } else if arg == "--trust" {
                    if i + 1 >= rest.len() {
                        eprintln!("mistel-cli verify: --trust requires <file>");
                        return ExitCode::from(2);
                    }
                    trust = Some(rest[i + 1]);
                    i += 2;
                } else if arg.starts_with('-') || file.is_some() {
                    eprintln!("mistel-cli verify: unexpected argument {arg:?}");
                    return ExitCode::from(2);
                } else {
                    file = Some(arg);
                    i += 1;
                }
            }
            let Some(file) = file else {
                eprintln!("mistel-cli verify: missing <file>");
                return ExitCode::from(2);
            };
            let mut params = serde_json::Map::new();
            params.insert("path".to_string(), json!(file));
            if let Some(d) = dump {
                params.insert("dump".to_string(), json!(d));
            }
            if let Some(t) = trust {
                params.insert("trust".to_string(), json!(t));
            }
            match call_tool(&ctx, "artifact.verify", Value::Object(params)) {
                Ok(val) => {
                    let ok = val.get("ok").and_then(Value::as_bool).unwrap_or(false);
                    if as_json {
                        print_json(&val);
                    } else if let Ok(rep) = serde_json::from_value::<UniversalVerifyReport>(val) {
                        print_universal_verify_text(&rep);
                    }
                    if ok {
                        ExitCode::SUCCESS
                    } else {
                        ExitCode::from(1)
                    }
                }
                Err(e) => {
                    eprintln!("mistel-cli verify: {e}");
                    ExitCode::from(1)
                }
            }
        }
        ["verify-kit", rest @ ..] => {
            let mut file: Option<&str> = None;
            let mut dump: Option<&str> = None;
            let mut trust: Option<&str> = None;
            let mut as_json = false;
            let mut i = 0;
            while i < rest.len() {
                let arg = rest[i];
                if arg == "--json" {
                    as_json = true;
                    i += 1;
                } else if arg == "--dump" {
                    if i + 1 >= rest.len() {
                        eprintln!("mistel-cli verify-kit: --dump requires <dir>");
                        return ExitCode::from(2);
                    }
                    dump = Some(rest[i + 1]);
                    i += 2;
                } else if arg == "--trust" {
                    if i + 1 >= rest.len() {
                        eprintln!("mistel-cli verify-kit: --trust requires <file>");
                        return ExitCode::from(2);
                    }
                    trust = Some(rest[i + 1]);
                    i += 2;
                } else if arg.starts_with('-') || file.is_some() {
                    eprintln!("mistel-cli verify-kit: unexpected argument {arg:?}");
                    return ExitCode::from(2);
                } else {
                    file = Some(arg);
                    i += 1;
                }
            }
            let Some(file) = file else {
                eprintln!("mistel-cli verify-kit: missing <file.pnk>");
                return ExitCode::from(2);
            };
            let mut params = serde_json::Map::new();
            params.insert("path".to_string(), json!(file));
            if let Some(d) = dump {
                params.insert("dump".to_string(), json!(d));
            }
            if let Some(t) = trust {
                params.insert("trust".to_string(), json!(t));
            }
            match call_tool(&ctx, "kit.verify", Value::Object(params)) {
                Ok(val) => {
                    let ok = val.get("ok").and_then(Value::as_bool).unwrap_or(false);
                    if as_json {
                        print_json(&val);
                    } else if let Ok(rep) = serde_json::from_value::<KitVerifyReport>(val) {
                        print_kit_text(&rep);
                    }
                    if ok {
                        ExitCode::SUCCESS
                    } else {
                        ExitCode::from(1)
                    }
                }
                Err(e) => {
                    eprintln!("mistel-cli verify-kit: {e}");
                    ExitCode::from(1)
                }
            }
        }
        ["export", "peanuts", rest @ ..] => {
            let mut project_dir: Option<&str> = None;
            let mut output_path: Option<&str> = None;
            let mut dry_run = false;
            let mut as_json = false;
            let mut i = 0;
            while i < rest.len() {
                let arg = rest[i];
                if arg == "--json" {
                    as_json = true;
                    i += 1;
                } else if arg == "--dry-run" {
                    dry_run = true;
                    i += 1;
                } else if arg == "-o" || arg == "--output" {
                    if i + 1 >= rest.len() {
                        eprintln!("mistel-cli export peanuts: {arg} requires <out.pnk>");
                        return ExitCode::from(2);
                    }
                    output_path = Some(rest[i + 1]);
                    i += 2;
                } else if arg.starts_with('-') || project_dir.is_some() {
                    eprintln!("mistel-cli export peanuts: unexpected argument {arg:?}");
                    return ExitCode::from(2);
                } else {
                    project_dir = Some(arg);
                    i += 1;
                }
            }
            let Some(project_dir) = project_dir else {
                eprintln!("mistel-cli export peanuts: missing <project-dir>");
                return ExitCode::from(2);
            };
            let Some(output_path) = output_path else {
                eprintln!("mistel-cli export peanuts: missing -o <out.pnk>");
                return ExitCode::from(2);
            };
            match call_tool(
                &ctx,
                "kit.export",
                json!({
                    "project_dir": project_dir,
                    "output_path": output_path,
                    "dry_run": dry_run
                }),
            ) {
                Ok(val) => {
                    if as_json {
                        print_json(&val);
                    } else if let Ok(rep) = serde_json::from_value::<KitExportReport>(val) {
                        print_export_text(&rep);
                    }
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    eprintln!("mistel-cli export peanuts: {e}");
                    ExitCode::from(1)
                }
            }
        }
        ["export", rest @ ..] => {
            let mut target: Option<&str> = None;
            let mut project_dir: Option<&str> = None;
            let mut output_path: Option<&str> = None;
            let mut dry_run = false;
            let mut as_json = false;
            let mut i = 0;
            while i < rest.len() {
                let arg = rest[i];
                if arg == "--json" {
                    as_json = true;
                    i += 1;
                } else if arg == "--dry-run" {
                    dry_run = true;
                    i += 1;
                } else if arg == "--target" || arg == "-t" {
                    if i + 1 >= rest.len() {
                        eprintln!("mistel-cli export: {arg} requires <target>");
                        return ExitCode::from(2);
                    }
                    target = Some(rest[i + 1]);
                    i += 2;
                } else if arg == "-o" || arg == "--output" {
                    if i + 1 >= rest.len() {
                        eprintln!("mistel-cli export: {arg} requires <out>");
                        return ExitCode::from(2);
                    }
                    output_path = Some(rest[i + 1]);
                    i += 2;
                } else if arg.starts_with('-') || project_dir.is_some() {
                    eprintln!("mistel-cli export: unexpected argument {arg:?}");
                    return ExitCode::from(2);
                } else {
                    project_dir = Some(arg);
                    i += 1;
                }
            }
            let Some(target) = target else {
                eprintln!("mistel-cli export: missing --target <peanuts|mnmf>");
                return ExitCode::from(2);
            };
            let Some(project_dir) = project_dir else {
                eprintln!("mistel-cli export: missing <project-dir>");
                return ExitCode::from(2);
            };
            let Some(output_path) = output_path else {
                eprintln!("mistel-cli export: missing -o <out>");
                return ExitCode::from(2);
            };
            match call_tool(
                &ctx,
                "project.export",
                json!({
                    "target": target,
                    "project_dir": project_dir,
                    "output_path": output_path,
                    "dry_run": dry_run
                }),
            ) {
                Ok(val) => {
                    if as_json {
                        print_json(&val);
                    } else if let Ok(rep) = serde_json::from_value::<UniversalExportReport>(val) {
                        print_universal_export_text(&rep);
                    }
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    eprintln!("mistel-cli export: {e}");
                    ExitCode::from(1)
                }
            }
        }
        ["diff-kit", rest @ ..] => {
            let mut old_path: Option<&str> = None;
            let mut new_path: Option<&str> = None;
            let mut as_json = false;
            for &arg in rest {
                if arg == "--json" {
                    as_json = true;
                } else if arg.starts_with('-') {
                    eprintln!("mistel-cli diff-kit: unexpected argument {arg:?}");
                    return ExitCode::from(2);
                } else if old_path.is_none() {
                    old_path = Some(arg);
                } else if new_path.is_none() {
                    new_path = Some(arg);
                } else {
                    eprintln!("mistel-cli diff-kit: unexpected argument {arg:?}");
                    return ExitCode::from(2);
                }
            }
            let (Some(old_path), Some(new_path)) = (old_path, new_path) else {
                eprintln!("mistel-cli diff-kit: expected <old.pnk> <new.pnk>");
                return ExitCode::from(2);
            };
            match call_tool(
                &ctx,
                "kit.diff",
                json!({ "old_path": old_path, "new_path": new_path }),
            ) {
                Ok(val) => {
                    if as_json {
                        print_json(&val);
                    } else if let Ok(rep) = serde_json::from_value::<KitDiffReport>(val) {
                        print_diff_text(&rep);
                    }
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    eprintln!("mistel-cli diff-kit: {e}");
                    ExitCode::from(1)
                }
            }
        }
        ["display", "plan", rest @ ..] => {
            let mut screen_toml: Option<&str> = None;
            let mut aspect: Option<&str> = None;
            let mut mode: Option<&str> = None;
            let mut insets: Option<&str> = None;
            let mut panes: Option<&str> = None;
            let mut blyt: Option<&str> = None;
            let mut as_json = false;
            let mut i = 0;
            while i < rest.len() {
                let arg = rest[i];
                if arg == "--json" {
                    as_json = true;
                    i += 1;
                } else if arg == "--aspect" {
                    if i + 1 >= rest.len() {
                        eprintln!("mistel-cli display plan: --aspect requires <ratio>");
                        return ExitCode::from(2);
                    }
                    aspect = Some(rest[i + 1]);
                    i += 2;
                } else if arg == "--mode" {
                    if i + 1 >= rest.len() {
                        eprintln!("mistel-cli display plan: --mode requires handheld|docked");
                        return ExitCode::from(2);
                    }
                    mode = Some(rest[i + 1]);
                    i += 2;
                } else if arg == "--insets" {
                    if i + 1 >= rest.len() {
                        eprintln!("mistel-cli display plan: --insets requires l,t,r,b");
                        return ExitCode::from(2);
                    }
                    insets = Some(rest[i + 1]);
                    i += 2;
                } else if arg == "--panes" {
                    if i + 1 >= rest.len() {
                        eprintln!("mistel-cli display plan: --panes requires <panes.json>");
                        return ExitCode::from(2);
                    }
                    panes = Some(rest[i + 1]);
                    i += 2;
                } else if arg == "--blyt" {
                    if i + 1 >= rest.len() {
                        eprintln!("mistel-cli display plan: --blyt requires <file.bflyt|file.szs!layout.bflyt>");
                        return ExitCode::from(2);
                    }
                    blyt = Some(rest[i + 1]);
                    i += 2;
                } else if arg.starts_with('-') || screen_toml.is_some() {
                    eprintln!("mistel-cli display plan: unexpected argument {arg:?}");
                    return ExitCode::from(2);
                } else {
                    screen_toml = Some(arg);
                    i += 1;
                }
            }
            let Some(screen_toml) = screen_toml else {
                eprintln!("mistel-cli display plan: missing <screen.toml>");
                return ExitCode::from(2);
            };
            let Some(aspect) = aspect else {
                eprintln!("mistel-cli display plan: missing --aspect <ratio>");
                return ExitCode::from(2);
            };
            let mut params = serde_json::Map::new();
            params.insert("screen_toml_path".to_string(), json!(screen_toml));
            params.insert("aspect".to_string(), json!(aspect));
            if let Some(m) = mode {
                params.insert("mode".to_string(), json!(m));
            }
            if let Some(ins) = insets {
                params.insert("insets".to_string(), json!(ins));
            }
            if let Some(p) = panes {
                params.insert("panes_json_path".to_string(), json!(p));
            }
            if let Some(b) = blyt {
                params.insert("blyt_path".to_string(), json!(b));
            }
            match call_tool(&ctx, "display.plan", Value::Object(params)) {
                Ok(val) => {
                    if as_json {
                        print_json(&val);
                    } else if let Ok(rep) = serde_json::from_value::<DisplayPlanReport>(val) {
                        print_display_plan_text(&rep);
                    }
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    eprintln!("mistel-cli display plan: {e}");
                    ExitCode::from(1)
                }
            }
        }
        ["content", "list", rest @ ..] => {
            let mut file: Option<&str> = None;
            let mut inner: Option<&str> = None;
            let mut as_json = false;
            let mut i = 0;
            while i < rest.len() {
                let arg = rest[i];
                if arg == "--json" {
                    as_json = true;
                    i += 1;
                } else if arg == "--inner" {
                    if i + 1 >= rest.len() {
                        eprintln!("mistel-cli content list: --inner requires <member>");
                        return ExitCode::from(2);
                    }
                    inner = Some(rest[i + 1]);
                    i += 2;
                } else if arg.starts_with('-') || file.is_some() {
                    eprintln!("mistel-cli content list: unexpected argument {arg:?}");
                    return ExitCode::from(2);
                } else {
                    file = Some(arg);
                    i += 1;
                }
            }
            let Some(file) = file else {
                eprintln!("mistel-cli content list: missing <file>");
                return ExitCode::from(2);
            };
            let mut params = serde_json::Map::new();
            params.insert("path".to_string(), json!(file));
            if let Some(m) = inner {
                params.insert("inner".to_string(), json!(m));
            }
            match call_tool(&ctx, "content.list", Value::Object(params)) {
                Ok(val) => {
                    if as_json {
                        print_json(&val);
                    } else if let Ok(rep) = serde_json::from_value::<ContentListReport>(val) {
                        print_content_list_text(&rep);
                    }
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    eprintln!("mistel-cli content list: {e}");
                    ExitCode::from(1)
                }
            }
        }
        ["content", "preview", rest @ ..] => {
            let mut target: Option<&str> = None;
            let mut recipes: Vec<&str> = Vec::new();
            let mut features: Vec<&str> = Vec::new();
            let mut locale: Option<&str> = None;
            let mut as_json = false;
            let mut i = 0;
            while i < rest.len() {
                let arg = rest[i];
                if arg == "--json" {
                    as_json = true;
                    i += 1;
                } else if arg == "--target" {
                    if i + 1 >= rest.len() {
                        eprintln!("mistel-cli content preview: --target requires <orig-file>");
                        return ExitCode::from(2);
                    }
                    target = Some(rest[i + 1]);
                    i += 2;
                } else if arg == "--recipe" {
                    if i + 1 >= rest.len() {
                        eprintln!("mistel-cli content preview: --recipe requires <file.toml>");
                        return ExitCode::from(2);
                    }
                    recipes.push(rest[i + 1]);
                    i += 2;
                } else if arg == "--feature" {
                    if i + 1 >= rest.len() {
                        eprintln!("mistel-cli content preview: --feature requires <name>");
                        return ExitCode::from(2);
                    }
                    features.push(rest[i + 1]);
                    i += 2;
                } else if arg == "--locale" {
                    if i + 1 >= rest.len() {
                        eprintln!("mistel-cli content preview: --locale requires <lang>");
                        return ExitCode::from(2);
                    }
                    locale = Some(rest[i + 1]);
                    i += 2;
                } else {
                    eprintln!("mistel-cli content preview: unexpected argument {arg:?}");
                    return ExitCode::from(2);
                }
            }
            let Some(target) = target else {
                eprintln!("mistel-cli content preview: missing --target <orig-file>");
                return ExitCode::from(2);
            };
            if recipes.is_empty() {
                eprintln!("mistel-cli content preview: missing --recipe <r1.toml>");
                return ExitCode::from(2);
            }
            let mut params = serde_json::Map::new();
            params.insert("target".to_string(), json!(target));
            params.insert("recipes".to_string(), json!(recipes));
            if !features.is_empty() {
                params.insert("features".to_string(), json!(features));
            }
            if let Some(loc) = locale {
                params.insert("locale".to_string(), json!(loc));
            }
            match call_tool(&ctx, "content.preview", Value::Object(params)) {
                Ok(val) => {
                    if as_json {
                        print_json(&val);
                    } else if let Ok(rep) = serde_json::from_value::<ContentMergeReport>(val) {
                        print_content_merge_text(&rep);
                    }
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    eprintln!("mistel-cli content preview: {e}");
                    ExitCode::from(1)
                }
            }
        }
        ["content", "apply", rest @ ..] => {
            let mut input: Option<&str> = None;
            let mut output: Option<&str> = None;
            let mut recipes: Vec<PathBuf> = Vec::new();
            let mut features: Vec<String> = Vec::new();
            let mut locale: Option<&str> = None;
            let mut as_json = false;
            let mut i = 0;
            while i < rest.len() {
                let arg = rest[i];
                if arg == "--json" {
                    as_json = true;
                    i += 1;
                } else if arg == "--input" {
                    if i + 1 >= rest.len() {
                        eprintln!("mistel-cli content apply: --input requires <orig-file>");
                        return ExitCode::from(2);
                    }
                    input = Some(rest[i + 1]);
                    i += 2;
                } else if arg == "--output" || arg == "-o" {
                    if i + 1 >= rest.len() {
                        eprintln!("mistel-cli content apply: {arg} requires <overlay-out>");
                        return ExitCode::from(2);
                    }
                    output = Some(rest[i + 1]);
                    i += 2;
                } else if arg == "--recipe" {
                    if i + 1 >= rest.len() {
                        eprintln!("mistel-cli content apply: --recipe requires <file.toml>");
                        return ExitCode::from(2);
                    }
                    recipes.push(PathBuf::from(rest[i + 1]));
                    i += 2;
                } else if arg == "--feature" {
                    if i + 1 >= rest.len() {
                        eprintln!("mistel-cli content apply: --feature requires <name>");
                        return ExitCode::from(2);
                    }
                    features.push(rest[i + 1].to_string());
                    i += 2;
                } else if arg == "--locale" {
                    if i + 1 >= rest.len() {
                        eprintln!("mistel-cli content apply: --locale requires <lang>");
                        return ExitCode::from(2);
                    }
                    locale = Some(rest[i + 1]);
                    i += 2;
                } else {
                    eprintln!("mistel-cli content apply: unexpected argument {arg:?}");
                    return ExitCode::from(2);
                }
            }
            let Some(input) = input else {
                eprintln!("mistel-cli content apply: missing --input <orig-file>");
                return ExitCode::from(2);
            };
            let Some(output) = output else {
                eprintln!("mistel-cli content apply: missing --output <overlay-out>");
                return ExitCode::from(2);
            };
            if recipes.is_empty() {
                eprintln!("mistel-cli content apply: missing --recipe <r1.toml>");
                return ExitCode::from(2);
            }
            let mut opts = MergeOptions::with_features(features);
            if let Some(loc) = locale {
                opts.locale = loc.to_string();
            }
            match apply_content_recipes(Path::new(input), Path::new(output), &recipes, &opts) {
                Ok(rep) => {
                    if as_json {
                        if let Ok(val) = serde_json::to_value(&rep) {
                            print_json(&val);
                        }
                    } else {
                        print_content_apply_text(&rep);
                    }
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    eprintln!("mistel-cli content apply: {e}");
                    ExitCode::from(1)
                }
            }
        }
        ["check-patches", rest @ ..] => {
            let mut project_dir: Option<&str> = None;
            let mut dump_dir: Option<&str> = None;
            let mut as_json = false;
            let mut i = 0;
            while i < rest.len() {
                let arg = rest[i];
                if arg == "--json" {
                    as_json = true;
                    i += 1;
                } else if arg == "--dump" {
                    if i + 1 >= rest.len() {
                        eprintln!("mistel-cli check-patches: --dump requires <dir>");
                        return ExitCode::from(2);
                    }
                    dump_dir = Some(rest[i + 1]);
                    i += 2;
                } else if arg.starts_with('-') || project_dir.is_some() {
                    eprintln!("mistel-cli check-patches: unexpected argument {arg:?}");
                    return ExitCode::from(2);
                } else {
                    project_dir = Some(arg);
                    i += 1;
                }
            }
            let Some(project_dir) = project_dir else {
                eprintln!("mistel-cli check-patches: missing <project-dir>");
                return ExitCode::from(2);
            };
            let mut params = serde_json::Map::new();
            params.insert("project_dir".to_string(), json!(project_dir));
            if let Some(d) = dump_dir {
                params.insert("dump_dir".to_string(), json!(d));
            }
            match call_tool(&ctx, "profile.check_patches", Value::Object(params)) {
                Ok(val) => {
                    let valid = val.get("valid").and_then(Value::as_bool).unwrap_or(false);
                    if as_json {
                        print_json(&val);
                    } else if let Ok(rep) = serde_json::from_value::<PatchesCheckReport>(val) {
                        print_patches_check_text(&rep);
                    }
                    if valid {
                        ExitCode::SUCCESS
                    } else {
                        ExitCode::from(1)
                    }
                }
                Err(e) => {
                    eprintln!("mistel-cli check-patches: {e}");
                    ExitCode::from(1)
                }
            }
        }
        ["recomp", rest @ ..] => run_recomp(&ctx, rest),
        _ => {
            eprintln!("mistel-cli: unknown command\n\n{USAGE}");
            ExitCode::from(2)
        }
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    run(&args)
}
