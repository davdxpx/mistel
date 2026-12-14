//! Central command registry combining all modular command groups.

pub mod cheats;
pub mod content;
pub mod general;
pub mod keys;
pub mod kit;
pub mod lab;
pub mod project;
pub mod recomp;

use std::process::ExitCode;

use mistel_core::agent::AgentContext;

use crate::cli::{exit_code, CommandSpec, EXIT_FAIL};
use crate::output::OutputContext;

/// Collects every command specification into the single authoritative registry.
pub fn all_commands() -> Vec<CommandSpec> {
    let mut all = Vec::new();
    all.extend(project::specs());
    all.extend(kit::specs());
    all.extend(recomp::specs());
    all.extend(lab::specs());
    all.extend(content::specs());
    all.extend(cheats::specs());
    all.extend(keys::specs());
    all.extend(general::specs());
    all
}

/// Finds the longest matching command path (primary path or alias) for `tokens`.
pub fn match_command<'a>(
    tokens: &'a [&'a str],
    specs: &'a [CommandSpec],
) -> Option<(&'a CommandSpec, &'static [&'static str], &'a [&'a str])> {
    let mut best: Option<(&CommandSpec, &'static [&'static str], usize, bool)> = None;

    for spec in specs {
        if tokens.len() >= spec.path.len() && &tokens[..spec.path.len()] == spec.path {
            let len = spec.path.len();
            let replace = match best {
                None => true,
                Some((_, _, best_len, _)) => len > best_len,
            };
            if replace {
                best = Some((spec, spec.path, len, true));
            }
        }
        for &alias in spec.aliases {
            if tokens.len() >= alias.len() && &tokens[..alias.len()] == alias {
                let len = alias.len();
                let replace = match best {
                    None => true,
                    Some((_, _, best_len, is_primary)) => {
                        len > best_len || (len == best_len && !is_primary)
                    }
                };
                if replace {
                    best = Some((spec, alias, len, false));
                }
            }
        }
    }

    best.map(|(spec, matched, len, _)| (spec, matched, &tokens[len..]))
}

/// Dispatches a matched command path to its owning module handler.
pub fn dispatch_matched(
    matched_path: &[&str],
    args: &[&str],
    specs: &[CommandSpec],
    ctx: &AgentContext,
    out: &OutputContext,
) -> ExitCode {
    if matched_path == ["commands"] {
        return general::dispatch_commands(specs, args, out);
    }
    if matched_path == ["completion"] {
        return general::dispatch_completion(specs, args, out);
    }

    let handlers = [
        project::dispatch,
        kit::dispatch,
        recomp::dispatch,
        lab::dispatch,
        content::dispatch,
        cheats::dispatch,
        keys::dispatch,
        general::dispatch,
    ];

    for handler in handlers {
        if let Some(code) = handler(matched_path, args, ctx, out) {
            return code;
        }
    }

    eprintln!(
        "mistel-cli: internal error: command `{}` is registered but has no handler",
        matched_path.join(" ")
    );
    exit_code(EXIT_FAIL)
}
