//! Automatic root, group, and command help rendering driven by the [`CommandSpec`] registry.

use std::fmt::Write as _;

use crate::output::{paint, OutputContext, Tone};

use super::spec::{CommandSpec, FlagKind, Group};

/// Renders top-level help grouped cleanly into logical categories.
pub fn render_root_help(specs: &[CommandSpec], ctx: &OutputContext) -> String {
    let mut out = String::new();
    let ver = env!("CARGO_PKG_VERSION");

    let _ = writeln!(
        out,
        "{} {}",
        paint("mistel-cli", Tone::Accent, ctx.color),
        paint(
            &format!("v{ver} - Command-line workbench & local MCP server for Mistel"),
            Tone::Muted,
            ctx.color
        )
    );
    let _ = writeln!(
        out,
        "{}",
        paint(&"-".repeat(ctx.width.min(68)), Tone::Muted, ctx.color)
    );

    let _ = writeln!(out, "\n{}", paint("USAGE", Tone::Info, ctx.color));
    let _ = writeln!(out, "  mistel-cli [global flags] <command> [args]");
    let _ = writeln!(out, "  mistel-cli <group> --help");
    let _ = writeln!(out, "  mistel-cli <command> --help");

    let max_cmd_w = specs
        .iter()
        .map(|s| s.primary_name().len())
        .max()
        .unwrap_or(24)
        .max(24);

    for &group in Group::ALL {
        let group_specs: Vec<&CommandSpec> = specs.iter().filter(|s| s.group == group).collect();
        if group_specs.is_empty() {
            continue;
        }
        let _ = writeln!(
            out,
            "\n{} {}",
            paint(group.title(), Tone::Accent, ctx.color),
            paint(&format!("({})", group.slug()), Tone::Muted, ctx.color)
        );
        for spec in group_specs {
            let name = spec.primary_name();
            let pad = max_cmd_w.saturating_sub(name.len()) + 2;
            let _ = writeln!(
                out,
                "  {}{}{}",
                paint(&name, Tone::Plain, ctx.color),
                " ".repeat(pad),
                spec.summary
            );
        }
    }

    let _ = writeln!(out, "\n{}", paint("GLOBAL FLAGS", Tone::Info, ctx.color));
    for (flag, desc) in [
        (
            "-f, --format <fmt>",
            "Output format: table (default), json, or ndjson",
        ),
        ("--json", "Shorthand for --format json"),
        (
            "--color <mode>",
            "Terminal color: auto (default), always, or never",
        ),
        (
            "--no-color",
            "Disable ANSI colors (also honors NO_COLOR / TERM=dumb)",
        ),
        ("-q, --quiet", "Suppress non-essential hints"),
        ("-v, --verbose", "Include extra diagnostics when available"),
        ("--cwd <dir>", "Run command relative to <dir>"),
        ("-h, --help", "Show help for root, group, or command"),
        ("--version", "Print CLI version metadata"),
    ] {
        let _ = writeln!(out, "  {flag:<22}  {desc}");
    }

    let _ = writeln!(out, "\n{}", paint("EXIT CODES", Tone::Info, ctx.color));
    for (code, desc) in [
        ("0", "Success"),
        ("1", "Runtime, validation, or verification failure"),
        ("2", "Invalid arguments or unknown command"),
        ("3", "Security, trust, or policy refusal"),
        ("4", "Missing external tool, ADB, or engine prerequisite"),
    ] {
        let _ = writeln!(out, "  {code:<4}  {desc}");
    }

    let _ = writeln!(out, "\n{}", paint("EXAMPLES", Tone::Info, ctx.color));
    for ex in [
        "mistel-cli project init --blank -o ./my-kit --title-id 0100000000ABC000 --name \"My Kit\"",
        "mistel-cli project validate ./my-kit",
        "mistel-cli toolchain status",
        "mistel-cli export --target peanuts ./my-kit -o ./out.pnk",
        "mistel-cli commands --json",
    ] {
        let _ = writeln!(out, "  $ {ex}");
    }

    out
}

/// Renders help for a single command [`Group`].
pub fn render_group_help(group: Group, specs: &[CommandSpec], ctx: &OutputContext) -> String {
    let mut out = String::new();
    let _ = writeln!(
        out,
        "{} {}",
        paint(
            &format!("mistel-cli {}", group.slug()),
            Tone::Accent,
            ctx.color
        ),
        paint(&format!("- {}", group.title()), Tone::Muted, ctx.color)
    );
    let _ = writeln!(out, "{}", group.description());
    let _ = writeln!(
        out,
        "{}",
        paint(&"-".repeat(ctx.width.min(64)), Tone::Muted, ctx.color)
    );

    let group_specs: Vec<&CommandSpec> = specs.iter().filter(|s| s.group == group).collect();
    let max_w = group_specs
        .iter()
        .map(|s| s.primary_name().len())
        .max()
        .unwrap_or(20);

    let _ = writeln!(out, "\n{}", paint("COMMANDS", Tone::Info, ctx.color));
    for spec in group_specs {
        let name = spec.primary_name();
        let pad = max_w.saturating_sub(name.len()) + 2;
        let _ = writeln!(out, "  {name}{}{}", " ".repeat(pad), spec.summary);
    }
    let _ = writeln!(
        out,
        "\nRun `mistel-cli <command> --help` for full arguments and examples."
    );
    out
}

/// Renders detailed help for a single [`CommandSpec`].
pub fn render_command_help(spec: &CommandSpec, ctx: &OutputContext) -> String {
    let mut out = String::new();
    let primary = spec.primary_name();

    let _ = writeln!(
        out,
        "{}  {}",
        paint(&format!("mistel-cli {primary}"), Tone::Accent, ctx.color),
        paint(
            &format!("[{} | {}]", spec.group.slug(), spec.locality.label()),
            Tone::Muted,
            ctx.color
        )
    );
    let _ = writeln!(out, "{}", spec.summary);
    if !spec.description.is_empty() && spec.description != spec.summary {
        let _ = writeln!(out, "\n{}", spec.description);
    }

    let mut usage = format!("  mistel-cli {primary}");
    for arg in spec.args {
        if arg.variadic {
            if arg.required {
                let _ = write!(usage, " <{}>...", arg.name);
            } else {
                let _ = write!(usage, " [{}...]", arg.name);
            }
        } else if arg.required {
            let _ = write!(usage, " <{}>", arg.name);
        } else {
            let _ = write!(usage, " [{}]", arg.name);
        }
    }
    if !spec.flags.is_empty() {
        usage.push_str(" [options]");
    }
    let _ = writeln!(out, "\n{}\n{usage}", paint("USAGE", Tone::Info, ctx.color));

    if !spec.aliases.is_empty() {
        let aliases: Vec<String> = spec.aliases.iter().map(|a| a.join(" ")).collect();
        let _ = writeln!(
            out,
            "\n{}\n  {}",
            paint("ALIASES", Tone::Info, ctx.color),
            aliases.join(", ")
        );
    }

    if !spec.args.is_empty() {
        let _ = writeln!(out, "\n{}", paint("ARGUMENTS", Tone::Info, ctx.color));
        let max_w = spec
            .args
            .iter()
            .map(|a| a.name.len() + 4)
            .max()
            .unwrap_or(14);
        for arg in spec.args {
            let label = if arg.required {
                format!("<{}>", arg.name)
            } else {
                format!("[{}]", arg.name)
            };
            let pad = max_w.saturating_sub(label.len()) + 2;
            let _ = writeln!(out, "  {label}{}{}", " ".repeat(pad), arg.description);
        }
    }

    if !spec.flags.is_empty() {
        let _ = writeln!(out, "\n{}", paint("OPTIONS", Tone::Info, ctx.color));
        let formatted: Vec<(String, String)> = spec
            .flags
            .iter()
            .map(|f| {
                let mut left = String::new();
                if let Some(ch) = f.short {
                    let _ = write!(left, "-{ch}, ");
                } else {
                    left.push_str("    ");
                }
                let _ = write!(left, "--{}", f.long);
                match f.kind {
                    FlagKind::Bool => {}
                    FlagKind::String(ph) => {
                        let _ = write!(left, " <{ph}>");
                    }
                    FlagKind::Repeatable(ph) => {
                        let _ = write!(left, " <{ph}>...");
                    }
                }
                let mut right = f.description.to_string();
                if let Some(def) = f.default {
                    let _ = write!(right, " [default: {def}]");
                }
                (left, right)
            })
            .collect();
        let max_w = formatted.iter().map(|(l, _)| l.len()).max().unwrap_or(20);
        for (left, right) in formatted {
            let pad = max_w.saturating_sub(left.len()) + 2;
            let _ = writeln!(out, "  {left}{}{right}", " ".repeat(pad));
        }
    }

    if !spec.examples.is_empty() {
        let _ = writeln!(out, "\n{}", paint("EXAMPLES", Tone::Info, ctx.color));
        for ex in spec.examples {
            let _ = writeln!(out, "  $ {ex}");
        }
    }

    out
}
