//! Command-line and local MCP server entrypoint for Mistel.

#![deny(unsafe_code)]

#[allow(dead_code, unused_imports)]
mod cli;
mod mcp;
#[allow(dead_code, unused_imports)]
mod output;

use std::collections::{HashMap, HashSet};
use std::io;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use mistel_core::agent::{call_tool, AgentContext};
use mistel_core::content_patch::{
    apply_content_recipes, ContentApplyReport, ContentListReport, ContentMergeReport, MergeOptions,
};
use mistel_core::display_plan::DisplayPlanReport;
use mistel_core::dump::DumpReport;
use mistel_core::error::write_atomic;
use mistel_core::kit_cert::{
    inspect_kit_cert_bytes, inspect_kit_cert_file, issue_kit_cert, parse_pubkey_input,
    parse_revoked_input, parse_root_keys_map, read_secret_seed_file, CertificateInfo,
    DelegationRole, MAX_CERT_FILE,
};
use mistel_core::kit_export::{
    export_signed_peanuts_kit_with_cert, ExportOptions, KitExportReport,
};
use mistel_core::kit_verify::{
    load_trust_list_file, verify_kit_file_with_options, KitDiffReport, KitVerifyReport,
    VerifyOptions,
};
use mistel_core::lab::{LabDiscoveryReport, LabPullReport, LabPushReport, SmokeReport};
use mistel_core::profile_edit::{
    compile_runtime_profile, CompileProfileReport, PatchesCheckReport,
};
use mistel_core::project::ProjectInitReport;
use mistel_core::recomp::{
    ConnectEngineOptions, ConnectEngineReport, EngineDescriptor, RecompBuildImporterReport,
    RecompDiagnoseReport, RecompDoctorReport, RecompGuideReport, RecompIngestReport,
    RecompPackReport, RecompPortUpdateReport, RecompProbeReport, RecompSurveyReport,
};
use mistel_core::targets::peanuts::PeanutsTarget;
use mistel_core::targets::{
    verify_artifact_with_options, TargetInfo, UniversalExportReport, UniversalVerifyReport,
};
use mistel_core::Seed;
use serde_json::{json, Value};

const USAGE: &str = "\
mistel-cli: command-line and local MCP server for Mistel

Usage:
  mistel-cli init <dump-dir> -o <project-dir> [--name <name>] [--targets peanuts,mnmf] [--force] [--json]
  mistel-cli targets list [--json]
  mistel-cli export --target <peanuts|mnmf> <project-dir> -o <out> [--key <file>]... [--cert <kit.cert>] [--dry-run] [--json]
  mistel-cli export peanuts <project-dir> -o <out.pnk> [--key <file>]... [--cert <kit.cert>] [--dry-run] [--json]
  mistel-cli verify <file> [--dump <dir>] [--trust <file>] [--root-key <hex|file>] [--revoked <file>] [--date <YYYY-MM-DD>] [--json]
  mistel-cli verify-kit <file.pnk> [--dump <dir>] [--trust <file>] [--root-key <hex|file>] [--revoked <file>] [--date <YYYY-MM-DD>] [--json]
  mistel-cli kit cert inspect <kit.cert> [--root-key <hex|file>] [--revoked <file>] [--date <YYYY-MM-DD>] [--json]
  mistel-cli kit cert issue --root-key-file <file> --subject-pubkey <hex|b64|pubfile> --role <official_catalog|trusted_ci|maintainer> [--scope <tid[,tid...]>] [--valid-from <YYYY-MM-DD>] [--expires-at <YYYY-MM-DD>] -o <kit.cert> [--json]
  mistel-cli kit compile-profile <project-dir> [-o <profile.bin>] [--json]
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
    if let Some(ref root_id) = report.signature.delegated_by_root {
        println!(
            "delegation: root={}, role={}",
            root_id,
            report
                .signature
                .delegation_role
                .as_deref()
                .unwrap_or("unknown")
        );
    }
    if let Some(ref cert) = report.signature.certificate {
        println!(
            "certificate: role={}, delegated_key_id={}, root_trusted={:?}, revoked={}, date_valid={:?}",
            cert.role.as_deref().unwrap_or("unknown"),
            cert.delegated_key_id.as_deref().unwrap_or("none"),
            cert.root_trusted,
            cert.revoked,
            cert.date_valid
        );
    }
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
    if let Some(root_id) = report.details["signature"]["delegatedByRoot"].as_str() {
        println!(
            "delegation: root={}, role={}",
            root_id,
            report.details["signature"]["delegationRole"]
                .as_str()
                .unwrap_or("unknown")
        );
    }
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

fn print_cert_text(info: &CertificateInfo) {
    println!("present: {}", info.present);
    println!("format: {}", info.format.as_deref().unwrap_or("unknown"));
    println!(
        "delegated_key_id: {}",
        info.delegated_key_id.as_deref().unwrap_or("none")
    );
    println!("role: {}", info.role.as_deref().unwrap_or("none"));
    if !info.scope_title_ids.is_empty() {
        println!("scope_title_ids: {}", info.scope_title_ids.join(", "));
    }
    if info.valid_from.is_some() || info.expires_at.is_some() {
        println!(
            "validity: {} .. {}",
            info.valid_from.as_deref().unwrap_or("-"),
            info.expires_at.as_deref().unwrap_or("-")
        );
    }
    println!(
        "signed_by_root_key_id: {}",
        info.signed_by_root_key_id.as_deref().unwrap_or("none")
    );
    println!(
        "root_trusted: {:?} | revoked: {} | date_valid: {:?} (at {:?})",
        info.root_trusted, info.revoked, info.date_valid, info.valid_at_date
    );
    for e in &info.errors {
        println!("error: {e}");
    }
}

fn print_compile_profile_text(report: &CompileProfileReport) {
    println!("ok: {}", report.ok);
    println!("runtime: {}", report.runtime_path);
    if let Some(ref out) = report.output_path {
        println!("output: {} (written={})", out, report.written);
    }
    println!(
        "profile.bin: {} bytes, magic={}, format_v={}, sha256={}",
        report.byte_len, report.magic, report.format_version, report.sha256
    );
    println!(
        "engine_family={}, mem_mode={}, spin_budget_us={}, driver_overrides={}, legacy_env={}",
        report.engine_family,
        report.mem_mode,
        report.spin_budget_us,
        report.driver_override_count,
        report.legacy_env_count
    );
}

struct VerifyCliArgs<'a> {
    file: &'a str,
    dump: Option<&'a str>,
    trust: Option<&'a str>,
    root_key: Option<&'a str>,
    revoked: Option<&'a str>,
    date: Option<&'a str>,
    as_json: bool,
}

fn parse_verify_args<'a>(
    rest: &[&'a str],
    cmd: &str,
    missing_msg: &str,
) -> Result<VerifyCliArgs<'a>, ExitCode> {
    let mut file: Option<&'a str> = None;
    let mut dump: Option<&'a str> = None;
    let mut trust: Option<&'a str> = None;
    let mut root_key: Option<&'a str> = None;
    let mut revoked: Option<&'a str> = None;
    let mut date: Option<&'a str> = None;
    let mut as_json = false;
    let mut i = 0;
    while i < rest.len() {
        let arg = rest[i];
        if arg == "--json" {
            as_json = true;
            i += 1;
        } else if matches!(
            arg,
            "--dump" | "--trust" | "--root-key" | "--revoked" | "--date"
        ) {
            if i + 1 >= rest.len() {
                let placeholder = match arg {
                    "--dump" => "<dir>",
                    "--root-key" => "<hex|file>",
                    "--date" => "<YYYY-MM-DD>",
                    _ => "<file>",
                };
                eprintln!("mistel-cli {cmd}: {arg} requires {placeholder}");
                return Err(ExitCode::from(2));
            }
            let val = rest[i + 1];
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
            eprintln!("mistel-cli {cmd}: unexpected argument {arg:?}");
            return Err(ExitCode::from(2));
        } else {
            file = Some(arg);
            i += 1;
        }
    }
    let Some(file) = file else {
        eprintln!("mistel-cli {cmd}: {missing_msg}");
        return Err(ExitCode::from(2));
    };
    Ok(VerifyCliArgs {
        file,
        dump,
        trust,
        root_key,
        revoked,
        date,
        as_json,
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

fn run_kit(args: &[&str]) -> ExitCode {
    match args {
        ["cert", "inspect", rest @ ..] => {
            let mut cert_path: Option<&str> = None;
            let mut root_key: Option<&str> = None;
            let mut revoked: Option<&str> = None;
            let mut date: Option<&str> = None;
            let mut as_json = false;
            let mut i = 0;
            while i < rest.len() {
                let arg = rest[i];
                if arg == "--json" {
                    as_json = true;
                    i += 1;
                } else if matches!(arg, "--root-key" | "--revoked" | "--date") {
                    if i + 1 >= rest.len() {
                        eprintln!("mistel-cli kit cert inspect: {arg} requires a value");
                        return ExitCode::from(2);
                    }
                    match arg {
                        "--root-key" => root_key = Some(rest[i + 1]),
                        "--revoked" => revoked = Some(rest[i + 1]),
                        "--date" => date = Some(rest[i + 1]),
                        _ => {}
                    }
                    i += 2;
                } else if arg.starts_with('-') || cert_path.is_some() {
                    eprintln!("mistel-cli kit cert inspect: unexpected argument {arg:?}");
                    return ExitCode::from(2);
                } else {
                    cert_path = Some(arg);
                    i += 1;
                }
            }
            let Some(cert_path) = cert_path else {
                eprintln!("mistel-cli kit cert inspect: missing <kit.cert>");
                return ExitCode::from(2);
            };
            let trust_ctx = match load_root_and_revoked(root_key, revoked) {
                Ok(pair) => pair,
                Err(e) => {
                    eprintln!("mistel-cli kit cert inspect: {e}");
                    return ExitCode::from(1);
                }
            };
            match inspect_kit_cert_file(
                Path::new(cert_path),
                trust_ctx.root_keys.as_ref(),
                trust_ctx.revoked_ids.as_ref(),
                date,
            ) {
                Ok(info) => {
                    let ok = info.errors.is_empty() && !info.revoked;
                    if as_json {
                        if let Ok(val) = serde_json::to_value(&info) {
                            print_json(&val);
                        }
                    } else {
                        print_cert_text(&info);
                    }
                    if ok {
                        ExitCode::SUCCESS
                    } else {
                        ExitCode::from(1)
                    }
                }
                Err(e) => {
                    eprintln!("mistel-cli kit cert inspect: {e}");
                    ExitCode::from(1)
                }
            }
        }
        ["cert", "issue", rest @ ..] => {
            let mut root_key_file: Option<&str> = None;
            let mut subject_pubkey: Option<&str> = None;
            let mut role_str: Option<&str> = None;
            let mut scope: Vec<String> = Vec::new();
            let mut valid_from: Option<&str> = None;
            let mut expires_at: Option<&str> = None;
            let mut output_path: Option<&str> = None;
            let mut as_json = false;
            let mut i = 0;
            while i < rest.len() {
                let arg = rest[i];
                if arg == "--json" {
                    as_json = true;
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
                    if i + 1 >= rest.len() {
                        eprintln!("mistel-cli kit cert issue: {arg} requires a value");
                        return ExitCode::from(2);
                    }
                    let val = rest[i + 1];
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
                    eprintln!("mistel-cli kit cert issue: unexpected argument {arg:?}");
                    return ExitCode::from(2);
                }
            }
            let Some(root_key_file) = root_key_file else {
                eprintln!("mistel-cli kit cert issue: missing --root-key-file <file>");
                return ExitCode::from(2);
            };
            let Some(subject_pubkey) = subject_pubkey else {
                eprintln!("mistel-cli kit cert issue: missing --subject-pubkey <hex|b64|pubfile>");
                return ExitCode::from(2);
            };
            let Some(role_raw) = role_str else {
                eprintln!("mistel-cli kit cert issue: missing --role <official_catalog|trusted_ci|maintainer>");
                return ExitCode::from(2);
            };
            let Some(role) = DelegationRole::parse(role_raw) else {
                eprintln!("mistel-cli kit cert issue: unknown role {role_raw:?}");
                return ExitCode::from(2);
            };
            let Some(output_path) = output_path else {
                eprintln!("mistel-cli kit cert issue: missing -o <kit.cert>");
                return ExitCode::from(2);
            };

            let run_issue = || -> mistel_core::Result<(CertificateInfo, usize)> {
                let root_seed = read_secret_seed_file(Path::new(root_key_file))?;
                let subject_pk = parse_pubkey_input(subject_pubkey)?;
                let cert_bytes =
                    issue_kit_cert(&root_seed, subject_pk, role, scope, valid_from, expires_at)?;
                let out = Path::new(output_path);
                if let Some(parent) = out.parent().filter(|p| !p.as_os_str().is_empty()) {
                    std::fs::create_dir_all(parent)
                        .map_err(|e| mistel_core::error::io_error(parent, &e))?;
                }
                write_atomic(out, &cert_bytes)?;
                let info = inspect_kit_cert_bytes(&cert_bytes, None, None, None);
                Ok((info, cert_bytes.len()))
            };
            match run_issue() {
                Ok((info, byte_len)) => {
                    if as_json {
                        print_json(&json!({
                            "ok": true,
                            "outputPath": output_path,
                            "byteLen": byte_len,
                            "certificate": info,
                        }));
                    } else {
                        println!("ok: true");
                        println!("output: {output_path} ({byte_len} bytes)");
                        print_cert_text(&info);
                    }
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    eprintln!("mistel-cli kit cert issue: {e}");
                    ExitCode::from(1)
                }
            }
        }
        ["compile-profile", rest @ ..] => {
            let mut project_dir: Option<&str> = None;
            let mut output_path: Option<&str> = None;
            let mut as_json = false;
            let mut i = 0;
            while i < rest.len() {
                let arg = rest[i];
                if arg == "--json" {
                    as_json = true;
                    i += 1;
                } else if arg == "-o" || arg == "--output" {
                    if i + 1 >= rest.len() {
                        eprintln!("mistel-cli kit compile-profile: {arg} requires <profile.bin>");
                        return ExitCode::from(2);
                    }
                    output_path = Some(rest[i + 1]);
                    i += 2;
                } else if arg.starts_with('-') || project_dir.is_some() {
                    eprintln!("mistel-cli kit compile-profile: unexpected argument {arg:?}");
                    return ExitCode::from(2);
                } else {
                    project_dir = Some(arg);
                    i += 1;
                }
            }
            let Some(project_dir) = project_dir else {
                eprintln!("mistel-cli kit compile-profile: missing <project-dir>");
                return ExitCode::from(2);
            };
            match compile_runtime_profile(Path::new(project_dir), output_path.map(Path::new)) {
                Ok(rep) => {
                    if as_json {
                        if let Ok(val) = serde_json::to_value(&rep) {
                            print_json(&val);
                        }
                    } else {
                        print_compile_profile_text(&rep);
                    }
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    eprintln!("mistel-cli kit compile-profile: {e}");
                    ExitCode::from(1)
                }
            }
        }
        _ => {
            eprintln!("mistel-cli kit: unknown subcommand\n\n{USAGE}");
            ExitCode::from(2)
        }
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
            let parsed = match parse_verify_args(rest, "verify", "missing <file>") {
                Ok(v) => v,
                Err(code) => return code,
            };
            let res =
                if parsed.root_key.is_some() || parsed.revoked.is_some() || parsed.date.is_some() {
                    let trust = match parsed.trust {
                        Some(p) => match load_trust_list_file(Path::new(p)) {
                            Ok(t) => Some(t),
                            Err(e) => {
                                eprintln!("mistel-cli verify: {e}");
                                return ExitCode::from(1);
                            }
                        },
                        None => None,
                    };
                    let trust_ctx = match load_root_and_revoked(parsed.root_key, parsed.revoked) {
                        Ok(pair) => pair,
                        Err(e) => {
                            eprintln!("mistel-cli verify: {e}");
                            return ExitCode::from(1);
                        }
                    };
                    let opts = VerifyOptions {
                        dump_dir: parsed.dump.map(Path::new),
                        trust: trust.as_ref(),
                        root_keys: trust_ctx.root_keys.as_ref(),
                        revoked_ids: trust_ctx.revoked_ids.as_ref(),
                        at_date: parsed.date,
                    };
                    verify_artifact_with_options(Path::new(parsed.file), &opts).and_then(|r| {
                        serde_json::to_value(r)
                            .map_err(|e| mistel_core::Error::Value(e.to_string()))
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
                    call_tool(&ctx, "artifact.verify", Value::Object(params))
                        .map_err(|e| mistel_core::Error::Value(e.to_string()))
                };
            match res {
                Ok(val) => {
                    let ok = val.get("ok").and_then(Value::as_bool).unwrap_or(false);
                    if parsed.as_json {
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
            let parsed = match parse_verify_args(rest, "verify-kit", "missing <file.pnk>") {
                Ok(v) => v,
                Err(code) => return code,
            };
            let res =
                if parsed.root_key.is_some() || parsed.revoked.is_some() || parsed.date.is_some() {
                    let trust = match parsed.trust {
                        Some(p) => match load_trust_list_file(Path::new(p)) {
                            Ok(t) => Some(t),
                            Err(e) => {
                                eprintln!("mistel-cli verify-kit: {e}");
                                return ExitCode::from(1);
                            }
                        },
                        None => None,
                    };
                    let trust_ctx = match load_root_and_revoked(parsed.root_key, parsed.revoked) {
                        Ok(pair) => pair,
                        Err(e) => {
                            eprintln!("mistel-cli verify-kit: {e}");
                            return ExitCode::from(1);
                        }
                    };
                    let opts = VerifyOptions {
                        dump_dir: parsed.dump.map(Path::new),
                        trust: trust.as_ref(),
                        root_keys: trust_ctx.root_keys.as_ref(),
                        revoked_ids: trust_ctx.revoked_ids.as_ref(),
                        at_date: parsed.date,
                    };
                    verify_kit_file_with_options(Path::new(parsed.file), &opts).and_then(|r| {
                        serde_json::to_value(r)
                            .map_err(|e| mistel_core::Error::Value(e.to_string()))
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
                    call_tool(&ctx, "kit.verify", Value::Object(params))
                        .map_err(|e| mistel_core::Error::Value(e.to_string()))
                };
            match res {
                Ok(val) => {
                    let ok = val.get("ok").and_then(Value::as_bool).unwrap_or(false);
                    if parsed.as_json {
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
            let mut key_files: Vec<&str> = Vec::new();
            let mut cert_file: Option<&str> = None;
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
                } else if arg == "--key" {
                    if i + 1 >= rest.len() {
                        eprintln!("mistel-cli export peanuts: --key requires <key_file>");
                        return ExitCode::from(2);
                    }
                    key_files.push(rest[i + 1]);
                    i += 2;
                } else if arg == "--cert" {
                    if i + 1 >= rest.len() {
                        eprintln!("mistel-cli export peanuts: --cert requires <kit.cert>");
                        return ExitCode::from(2);
                    }
                    cert_file = Some(rest[i + 1]);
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
            if cert_file.is_some() && key_files.is_empty() {
                eprintln!("mistel-cli export peanuts: --cert requires --key <key_file>");
                return ExitCode::from(2);
            }
            if key_files.is_empty() {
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
            } else {
                let (seeds, cert_bytes) = match read_signing_inputs(&key_files, cert_file) {
                    Ok(v) => v,
                    Err(e) => {
                        eprintln!("mistel-cli export peanuts: {e}");
                        return ExitCode::from(1);
                    }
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
                        if as_json {
                            if let Ok(val) = serde_json::to_value(&rep) {
                                print_json(&val);
                            }
                        } else {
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
        }
        ["export", rest @ ..] => {
            let mut target: Option<&str> = None;
            let mut project_dir: Option<&str> = None;
            let mut output_path: Option<&str> = None;
            let mut key_files: Vec<&str> = Vec::new();
            let mut cert_file: Option<&str> = None;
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
                } else if arg == "--key" {
                    if i + 1 >= rest.len() {
                        eprintln!("mistel-cli export: --key requires <key_file>");
                        return ExitCode::from(2);
                    }
                    key_files.push(rest[i + 1]);
                    i += 2;
                } else if arg == "--cert" {
                    if i + 1 >= rest.len() {
                        eprintln!("mistel-cli export: --cert requires <kit.cert>");
                        return ExitCode::from(2);
                    }
                    cert_file = Some(rest[i + 1]);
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
            if cert_file.is_some() && key_files.is_empty() {
                eprintln!("mistel-cli export: --cert requires --key <key_file>");
                return ExitCode::from(2);
            }
            if !key_files.is_empty() {
                if !target.trim().eq_ignore_ascii_case("peanuts") {
                    eprintln!(
                        "mistel-cli export: signed export with --key/--cert is only supported for target \"peanuts\""
                    );
                    return ExitCode::from(2);
                }
                let (seeds, cert_bytes) = match read_signing_inputs(&key_files, cert_file) {
                    Ok(v) => v,
                    Err(e) => {
                        eprintln!("mistel-cli export: {e}");
                        return ExitCode::from(1);
                    }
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
                        if as_json {
                            if let Ok(val) = serde_json::to_value(&rep) {
                                print_json(&val);
                            }
                        } else {
                            print_universal_export_text(&rep);
                        }
                        ExitCode::SUCCESS
                    }
                    Err(e) => {
                        eprintln!("mistel-cli export: {e}");
                        ExitCode::from(1)
                    }
                }
            } else {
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
                        } else if let Ok(rep) = serde_json::from_value::<UniversalExportReport>(val)
                        {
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
        }
        ["kit", rest @ ..] => run_kit(rest),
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn temp_dir(tag: &str) -> PathBuf {
        static N: AtomicUsize = AtomicUsize::new(0);
        let d = std::env::temp_dir().join(format!(
            "mistel-cli-unit-{tag}-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn run_args(args: &[&str]) -> ExitCode {
        let owned: Vec<String> = args.iter().map(|s| (*s).to_string()).collect();
        run(&owned)
    }

    #[test]
    fn cli_kit_cert_issue_inspect_export_verify_and_compile_profile() {
        let root = temp_dir("kit-cert-flow");
        let proj = root.join("proj");
        std::fs::create_dir_all(proj.join("profile")).unwrap();
        std::fs::write(
            proj.join("mistel.toml"),
            b"format = \"mistel-project/1\"\nid = \"example/0100000000abc000\"\ntitle_id = \"0100000000ABC000\"\n\
              name = \"CLI Cert Test\"\nversion = \"1.0.0\"\n[game]\nplatform = \"switch\"\nengine = \"ue4\"\n\
              [capabilities]\nruntime_tuning = true\n[targets.peanuts]\ncore_api = 2\nmin_app = \"0.3.0\"\n\
              profile_schema = 7\nshader_chain = 1\nengine_baseline = 14\n",
        )
        .unwrap();
        std::fs::write(
            proj.join("profile/game.tsv"),
            b"title\t0100000000ABC000\nengine\tue4\n",
        )
        .unwrap();
        std::fs::write(
            proj.join("profile/runtime.toml"),
            b"format = \"pnk-runtime/1\"\n[engine]\nfamily = \"ue4\"\npreset = \"ue4_v1\"\n[memory]\nmem_mode = \"standard\"\n",
        )
        .unwrap();

        let root_seed = [0x41u8; 32];
        let del_seed = [0x42u8; 32];
        let keys_dir = root.join("keys");
        std::fs::create_dir_all(&keys_dir).unwrap();
        let root_key_path = keys_dir.join("root.key");
        let root_pub_path = keys_dir.join("root.pub");
        let del_key_path = keys_dir.join("delegate.key");
        let del_pub_path = keys_dir.join("delegate.pub");
        let root_pub_txt =
            mistel_core::keys::public_text("root", &mncf::signature::public_key(&root_seed));
        let del_pub_txt =
            mistel_core::keys::public_text("delegate", &mncf::signature::public_key(&del_seed));
        std::fs::write(&root_pub_path, root_pub_txt).unwrap();
        std::fs::write(&del_pub_path, del_pub_txt).unwrap();
        let root_hex: String = root_seed.iter().map(|b| format!("{b:02x}")).collect();
        let del_hex: String = del_seed.iter().map(|b| format!("{b:02x}")).collect();
        std::fs::write(&root_key_path, format!("{root_hex}\n")).unwrap();
        std::fs::write(&del_key_path, format!("{del_hex}\n")).unwrap();

        let cert_path = root.join("kit.cert");
        assert_eq!(
            run_args(&[
                "kit",
                "cert",
                "issue",
                "--root-key-file",
                root_key_path.to_str().unwrap(),
                "--subject-pubkey",
                del_pub_path.to_str().unwrap(),
                "--role",
                "maintainer",
                "--scope",
                "0100000000ABC000",
                "--valid-from",
                "2026-01-01",
                "--expires-at",
                "2026-12-31",
                "-o",
                cert_path.to_str().unwrap(),
                "--json",
            ]),
            ExitCode::SUCCESS
        );
        assert!(cert_path.is_file());

        assert_eq!(
            run_args(&[
                "kit",
                "cert",
                "inspect",
                cert_path.to_str().unwrap(),
                "--root-key",
                root_pub_path.to_str().unwrap(),
                "--date",
                "2026-06-15",
                "--json",
            ]),
            ExitCode::SUCCESS
        );

        let pnk_out = root.join("signed.pnk");
        assert_eq!(
            run_args(&[
                "export",
                "peanuts",
                proj.to_str().unwrap(),
                "-o",
                pnk_out.to_str().unwrap(),
                "--key",
                del_key_path.to_str().unwrap(),
                "--cert",
                cert_path.to_str().unwrap(),
                "--json",
            ]),
            ExitCode::SUCCESS
        );
        assert!(pnk_out.is_file());

        assert_eq!(
            run_args(&[
                "verify-kit",
                pnk_out.to_str().unwrap(),
                "--root-key",
                root_pub_path.to_str().unwrap(),
                "--date",
                "2026-06-15",
                "--json",
            ]),
            ExitCode::SUCCESS
        );
        assert_eq!(
            run_args(&[
                "verify",
                pnk_out.to_str().unwrap(),
                "--root-key",
                root_pub_path.to_str().unwrap(),
                "--date",
                "2026-06-15",
                "--json",
            ]),
            ExitCode::SUCCESS
        );
        // Expired date must return failure exit code 1.
        assert_eq!(
            run_args(&[
                "verify-kit",
                pnk_out.to_str().unwrap(),
                "--root-key",
                root_pub_path.to_str().unwrap(),
                "--date",
                "2027-02-01",
            ]),
            ExitCode::from(1)
        );

        let bin_out = root.join("profile.bin");
        assert_eq!(
            run_args(&[
                "kit",
                "compile-profile",
                proj.to_str().unwrap(),
                "-o",
                bin_out.to_str().unwrap(),
                "--json",
            ]),
            ExitCode::SUCCESS
        );
        assert!(bin_out.is_file());

        std::fs::remove_dir_all(&root).unwrap();
    }
}
