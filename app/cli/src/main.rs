//! Command-line and local MCP server entrypoint for Mistel.

#![deny(unsafe_code)]

mod mcp;

use std::io;
use std::process::ExitCode;

use mistel_core::agent::{call_tool, AgentContext};
use mistel_core::dump::DumpReport;
use mistel_core::kit_verify::KitVerifyReport;
use mistel_core::lab::LabDiscoveryReport;
use serde_json::{json, Value};

const USAGE: &str = "\
mistel-cli: command-line and local MCP server for Mistel

Usage:
  mistel-cli dump inspect <dir> [--json]
  mistel-cli lab targets [--json]
  mistel-cli check <file.mncf> [--json]
  mistel-cli verify-kit <file.pnk> [--dump <dir>] [--json]
  mistel-cli mcp
  mistel-cli --help
  mistel-cli --version";

fn print_json(value: &Value) {
    println!(
        "{}",
        serde_json::to_string_pretty(value).unwrap_or_else(|_| value.to_string())
    );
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
    println!("signature: {}", report.signature.status);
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
    for w in &report.warnings {
        println!("warning: {w}");
    }
    for e in &report.errors {
        println!("error: {e}");
    }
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
        ["verify-kit", rest @ ..] => {
            let mut file: Option<&str> = None;
            let mut dump: Option<&str> = None;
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
            let params = match dump {
                Some(d) => json!({ "path": file, "dump": d }),
                None => json!({ "path": file }),
            };
            match call_tool(&ctx, "kit.verify", params) {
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
