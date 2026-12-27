//! Command-line workbench and local MCP server entrypoint for Mistel.

#![deny(unsafe_code)]

mod cli;
mod commands;
mod mcp;
mod output;

use std::path::PathBuf;
use std::process::ExitCode;

use mistel_core::agent::AgentContext;
use mistel_core::lab::LabRegistry;
use mistel_runtime::{device, settings, studio, AppPaths};

use cli::{
    exit_code, parse_global_args, render_command_help, render_group_help, render_root_help,
    suggest_commands, Group, EXIT_FAIL, EXIT_OK, EXIT_USAGE,
};
use output::{print_error, OutputContext, Terminal};

fn default_agent_context() -> AgentContext {
    let paths = AppPaths::resolve();
    let cfg = settings::load(&paths.config_dir).unwrap_or_default();
    let managed = device::install::managed_dir(&paths.data_dir);
    let env_adb = std::env::var_os("MISTEL_ADB")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from);
    let chosen = env_adb.as_deref().or(cfg.adb_path.as_deref());
    let (_, adb_status) = studio::resolve_studio_adb_status(chosen, Some(&managed));
    let adb_path = adb_status.path.map(PathBuf::from);
    AgentContext::with_lab(LabRegistry::with_adb_path(adb_path))
}

fn run_mcp_stdio() -> ExitCode {
    let ctx = default_agent_context();
    let stdin = std::io::stdin();
    let stdout = std::io::stdout();
    match mcp::serve_stdio(&ctx, stdin.lock(), stdout.lock()) {
        Ok(()) => exit_code(EXIT_OK),
        Err(e) => {
            eprintln!("mistel mcp: {e}");
            exit_code(EXIT_FAIL)
        }
    }
}

fn run(args: &[String]) -> ExitCode {
    if args.is_empty() && mistel_runtime::instance::is_sole_console_process() {
        if let Ok(exe) = std::env::current_exe() {
            if let Some(dir) = exe.parent() {
                let app_exe = dir.join("mistel-app.exe");
                if app_exe.is_file() && std::process::Command::new(&app_exe).spawn().is_ok() {
                    return exit_code(EXIT_OK);
                }
            }
        }
    }

    if args.len() == 1 && args[0] == "mcp" {
        return run_mcp_stdio();
    }

    let term = Terminal::detect();
    let (mut opts, rest) = match parse_global_args(args) {
        Ok(parsed) => parsed,
        Err(err) => {
            let err_ctx = OutputContext::from_opts(
                output::OutputFormat::Table,
                output::ColorMode::Auto,
                false,
                false,
                &term,
            );
            print_error(
                "",
                &err,
                Some("Run `mistel --help` for global flags."),
                &err_ctx,
            );
            return exit_code(EXIT_USAGE);
        }
    };

    let out = OutputContext::from_opts(opts.format, opts.color, opts.quiet, opts.verbose, &term);

    if let Some(dir) = opts.cwd.as_ref() {
        if let Err(err) = std::env::set_current_dir(dir) {
            print_error(
                "",
                &format!("cannot change directory to {}: {err}", dir.display()),
                None,
                &out,
            );
            return exit_code(EXIT_FAIL);
        }
    }

    if opts.version && rest.is_empty() {
        return commands::general::run_version(&out);
    }

    let specs = commands::all_commands();

    if rest.is_empty() {
        if opts.help {
            print!("{}", render_root_help(&specs, &out));
            return exit_code(EXIT_OK);
        }
        print!("{}", render_root_help(&specs, &out));
        return exit_code(EXIT_OK);
    }

    let mut tok_refs: Vec<&str> = rest.iter().map(String::as_str).collect();
    if tok_refs.first().copied() == Some("help") {
        opts.help = true;
        tok_refs.remove(0);
        if tok_refs.is_empty() {
            print!("{}", render_root_help(&specs, &out));
            return exit_code(EXIT_OK);
        }
    }

    if let Some((spec, matched_path, remaining)) = commands::match_command(&tok_refs, &specs) {
        if opts.help {
            print!("{}", render_command_help(spec, &out));
            return exit_code(EXIT_OK);
        }
        if spec.path == ["mcp"] {
            return run_mcp_stdio();
        }
        let ctx = default_agent_context();
        return commands::dispatch_matched(matched_path, remaining, &specs, &ctx, &out);
    }

    if tok_refs.len() == 1 {
        if let Some(group) = Group::from_slug(tok_refs[0]) {
            print!("{}", render_group_help(group, &specs, &out));
            return exit_code(EXIT_OK);
        }
    }

    let cmd_text = tok_refs
        .iter()
        .copied()
        .take_while(|t| !t.starts_with('-'))
        .take(3)
        .collect::<Vec<_>>()
        .join(" ");
    let suggestions = suggest_commands(&tok_refs, &specs);
    let hint = if !suggestions.is_empty() {
        format!("Did you mean: {}?", suggestions.join(", "))
    } else {
        "Run `mistel --help` or `mistel commands` to see available commands.".to_string()
    };
    let msg = if cmd_text.is_empty() {
        "unknown command".to_string()
    } else {
        format!("unknown command '{cmd_text}'")
    };
    print_error("", &msg, Some(&hint), &out);
    exit_code(EXIT_USAGE)
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    run(&args)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cli::args::levenshtein;
    use crate::cli::generate_completion;
    use crate::output::model::Align;
    use crate::output::render::render_blocks;
    use crate::output::{Block, Cell, Column, OutputFormat, Tone};
    use std::collections::HashSet;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn temp_dir(tag: &str) -> PathBuf {
        static N: AtomicUsize = AtomicUsize::new(0);
        let d = std::env::temp_dir().join(format!(
            "mistel-unit-{tag}-{}-{}",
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
    fn registry_all_commands_have_valid_help_and_unique_paths() {
        let specs = commands::all_commands();
        assert!(specs.len() >= 30);

        let mut seen = HashSet::new();
        let plain = OutputContext::plain();
        for spec in &specs {
            let key = spec.primary_name();
            assert!(!spec.path.is_empty());
            assert!(!spec.summary.trim().is_empty(), "empty summary on {key}");
            assert!(seen.insert(key.clone()), "duplicate command path: {key}");

            let help = render_command_help(spec, &plain);
            assert!(help.contains(&format!("mistel {key}")));
            assert!(help.contains("USAGE"));

            let tokens: Vec<&str> = spec.path.to_vec();
            let matched = commands::match_command(&tokens, &specs);
            assert!(matched.is_some(), "failed to match {key}");
            assert_eq!(matched.unwrap().0.primary_name(), key);
        }

        let root_help = render_root_help(&specs, &plain);
        assert!(root_help.contains("GLOBAL FLAGS"));
        assert!(root_help.contains("EXIT CODES"));
        for group in Group::ALL {
            let g_help = render_group_help(*group, &specs, &plain);
            assert!(g_help.contains(group.slug()));
        }
    }

    #[test]
    fn renderer_handles_wide_and_narrow_terminals_and_no_color() {
        let blocks = vec![
            Block::header_with_badge(
                "Mistel Test",
                Some("Subtitle line".to_string()),
                "OK",
                Tone::Ok,
            ),
            Block::Fields(vec![("Project".to_string(), Cell::accent("botw-kit"))]),
            Block::Table {
                columns: vec![
                    Column::new("Module"),
                    Column::new("Status").priority(1),
                    Column::new("Count").right().priority(2),
                ],
                rows: vec![vec![
                    Cell::plain("profile/runtime.toml"),
                    Cell::ok("valid"),
                    Cell::plain("4"),
                ]],
                empty_message: None,
            },
            Block::hint("Use --json for machine output"),
        ];

        let wide = OutputContext {
            format: OutputFormat::Table,
            color: false,
            stderr_color: false,
            width: 100,
            quiet: false,
            verbose: false,
        };
        let wide_text = render_blocks(&blocks, &wide);
        assert!(!wide_text.contains('\x1b'));
        assert!(wide_text.contains("Module"));
        assert!(wide_text.contains("profile/runtime.toml"));
        assert!(wide_text.contains("Hint:"));

        let narrow = OutputContext { width: 44, ..wide };
        let narrow_text = render_blocks(&blocks, &narrow);
        assert!(narrow_text.contains("-- Item 1 --"));
        assert!(narrow_text.contains("Module:"));

        let quiet = OutputContext {
            quiet: true,
            ..wide
        };
        assert!(!render_blocks(&blocks, &quiet).contains("Hint:"));

        let colored = OutputContext {
            color: true,
            ..wide
        };
        assert!(render_blocks(&blocks, &colored).contains("\x1b["));

        let align_check = Align::Left;
        assert_eq!(align_check, Align::Left);
    }

    #[test]
    fn global_flags_preserve_command_dash_o_and_port_update_version() {
        let args: Vec<String> = vec![
            "--format", "json", "export", "--target", "peanuts", "proj", "-o", "out.pnk",
        ]
        .into_iter()
        .map(String::from)
        .collect();
        let (opts, rest) = parse_global_args(&args).unwrap();
        assert_eq!(opts.format, OutputFormat::Json);
        assert_eq!(
            rest,
            vec!["export", "--target", "peanuts", "proj", "-o", "out.pnk"]
        );

        let port_args: Vec<String> =
            vec!["recomp", "port-update", "--version", "1.0.4", "--dry-run"]
                .into_iter()
                .map(String::from)
                .collect();
        let (opts2, rest2) = parse_global_args(&port_args).unwrap();
        assert!(!opts2.version);
        assert_eq!(
            rest2,
            vec!["recomp", "port-update", "--version", "1.0.4", "--dry-run"]
        );
    }

    #[test]
    fn unknown_command_suggests_closest_match_with_exit_2() {
        let specs = commands::all_commands();
        assert_eq!(levenshtein("projct", "project"), 1);
        let suggestions = suggest_commands(&["projct", "info"], &specs);
        assert!(suggestions.iter().any(|s| s == "project info"));

        assert_eq!(run_args(&["projct", "info"]), exit_code(EXIT_USAGE));
    }

    #[test]
    fn commands_and_completion_shells_succeed() {
        let specs = commands::all_commands();
        for shell in ["bash", "zsh", "fish", "powershell"] {
            let script = generate_completion(shell, &specs).unwrap();
            assert!(script.contains("mistel"));
            assert_eq!(run_args(&["completion", shell]), exit_code(EXIT_OK));
        }
        assert_eq!(run_args(&["completion", "tcsh"]), exit_code(EXIT_USAGE));
        assert_eq!(run_args(&["commands"]), exit_code(EXIT_OK));
        assert_eq!(
            run_args(&["commands", "--group", "kit", "--json"]),
            exit_code(EXIT_OK)
        );
        assert_eq!(run_args(&["--version"]), exit_code(EXIT_OK));
    }

    #[test]
    fn project_init_blank_info_validate_and_profile_roundtrip() {
        let root = temp_dir("project-v2");
        let proj = root.join("blank-kit");
        assert_eq!(
            run_args(&[
                "project",
                "init",
                "--blank",
                "-o",
                proj.to_str().unwrap(),
                "--title-id",
                "0100000000DEF000",
                "--name",
                "Blank Test Kit",
                "--engine",
                "ue4",
                "--json",
            ]),
            ExitCode::SUCCESS
        );
        assert!(proj.join("mistel.toml").is_file());

        assert_eq!(
            run_args(&["project", "info", proj.to_str().unwrap()]),
            ExitCode::SUCCESS
        );
        assert_eq!(
            run_args(&["project", "validate", proj.to_str().unwrap(), "--json"]),
            ExitCode::SUCCESS
        );
        assert_eq!(
            run_args(&["profile", "show", proj.to_str().unwrap()]),
            ExitCode::SUCCESS
        );
        assert_eq!(
            run_args(&[
                "profile",
                "set",
                proj.to_str().unwrap(),
                "memory.mem_mode",
                "large_pool",
                "--json"
            ]),
            ExitCode::SUCCESS
        );
        assert_eq!(
            run_args(&[
                "patches",
                "add-op",
                proj.to_str().unwrap(),
                "--name",
                "nop",
                "--id",
                "fps_nop",
                "--offset",
                "0x1000",
                "--bytes",
                "1f2003d5",
                "--json"
            ]),
            ExitCode::SUCCESS
        );
        assert_eq!(
            run_args(&[
                "project",
                "compat",
                "add-report",
                proj.to_str().unwrap(),
                "--status",
                "playable",
                "--device",
                "Test Device",
                "--json"
            ]),
            ExitCode::SUCCESS
        );

        std::fs::remove_dir_all(&root).unwrap();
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
              profile_schema = 8\nshader_chain = 2\nengine_baseline = 4\n",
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

    #[test]
    fn toolchain_status_and_devices_adb_status_work() {
        assert_eq!(
            run_args(&["toolchain", "status", "--json"]),
            ExitCode::SUCCESS
        );
        assert_eq!(
            run_args(&["devices", "adb-status", "--json"]),
            ExitCode::SUCCESS
        );
        assert_eq!(run_args(&["keys", "list", "--json"]), ExitCode::SUCCESS);
        assert_eq!(run_args(&["trust", "list", "--json"]), ExitCode::SUCCESS);
    }
}
