//! Global flag parsing and Levenshtein typo suggestions.
//!
//! Carefully avoids colliding with command-specific flags (`-o`/`--output` for output paths,
//! and `--version` on `recomp port-update --version <ver>`).

use std::path::PathBuf;

use crate::output::{ColorMode, OutputFormat};

use super::spec::CommandSpec;

/// Parsed global flags extracted from CLI arguments.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct GlobalOpts {
    pub format: OutputFormat,
    pub color: ColorMode,
    pub quiet: bool,
    pub verbose: bool,
    pub cwd: Option<PathBuf>,
    pub help: bool,
    pub version: bool,
}

/// Strips recognized global flags from `raw` while preserving all subcommand tokens and flags.
///
/// Rules:
/// - Never consumes `-o` or `--output` (many subcommands take `-o <path>`).
/// - Stops processing global flags once `"--"` or `"mcp"` (as first command token) is reached.
/// - Treats `--version` / `-V` as a global flag only before a command name appears (or if the
///   command is not `recomp port-update`, where `--version <ver>` takes a value).
pub fn parse_global_args(raw: &[String]) -> Result<(GlobalOpts, Vec<String>), String> {
    let mut opts = GlobalOpts::default();
    let mut rest: Vec<String> = Vec::with_capacity(raw.len());
    let mut i = 0;

    while i < raw.len() {
        let arg = &raw[i];
        if arg == "--" {
            rest.extend_from_slice(&raw[i + 1..]);
            break;
        }
        if rest.first().map(String::as_str) == Some("mcp") {
            rest.extend_from_slice(&raw[i..]);
            break;
        }

        if let Some(val) = arg.strip_prefix("--format=") {
            opts.format = OutputFormat::parse(val)?;
            i += 1;
            continue;
        }
        if arg == "--format" || arg == "-f" {
            let Some(val) = raw.get(i + 1) else {
                return Err(format!("{arg} requires a value (table|json|ndjson)"));
            };
            opts.format = OutputFormat::parse(val)?;
            i += 2;
            continue;
        }
        if arg == "--json" {
            opts.format = OutputFormat::Json;
            i += 1;
            continue;
        }

        if let Some(val) = arg.strip_prefix("--color=") {
            opts.color = ColorMode::parse(val)?;
            i += 1;
            continue;
        }
        if arg == "--color" {
            let Some(val) = raw.get(i + 1) else {
                return Err("--color requires a value (auto|always|never)".to_string());
            };
            opts.color = ColorMode::parse(val)?;
            i += 2;
            continue;
        }
        if arg == "--no-color" {
            opts.color = ColorMode::Never;
            i += 1;
            continue;
        }

        if arg == "-q" || arg == "--quiet" {
            opts.quiet = true;
            i += 1;
            continue;
        }
        if arg == "-v" || arg == "--verbose" {
            opts.verbose = true;
            i += 1;
            continue;
        }

        if let Some(val) = arg.strip_prefix("--cwd=") {
            if val.trim().is_empty() {
                return Err("--cwd requires a directory path".to_string());
            }
            opts.cwd = Some(PathBuf::from(val));
            i += 1;
            continue;
        }
        if arg == "--cwd" {
            let Some(val) = raw.get(i + 1) else {
                return Err("--cwd requires a directory path".to_string());
            };
            opts.cwd = Some(PathBuf::from(val));
            i += 2;
            continue;
        }

        if arg == "-h" || arg == "--help" {
            opts.help = true;
            i += 1;
            continue;
        }

        if (arg == "--version" || arg == "-V") && rest.is_empty() {
            opts.version = true;
            i += 1;
            continue;
        }

        rest.push(arg.clone());
        i += 1;
    }

    Ok((opts, rest))
}

/// Computes Damerau-free Levenshtein edit distance between two lowercase ASCII strings.
pub fn levenshtein(a: &str, b: &str) -> usize {
    let a_chars: Vec<char> = a.chars().collect();
    let b_chars: Vec<char> = b.chars().collect();
    let n = b_chars.len();
    let mut prev: Vec<usize> = (0..=n).collect();
    let mut curr = vec![0usize; n + 1];

    for (i, &ac) in a_chars.iter().enumerate() {
        curr[0] = i + 1;
        for (j, &bc) in b_chars.iter().enumerate() {
            let cost = usize::from(ac != bc);
            curr[j + 1] = (prev[j + 1] + 1).min(curr[j] + 1).min(prev[j] + cost);
        }
        std::mem::swap(&mut prev, &mut curr);
    }
    prev[n]
}

/// Returns up to 3 closest command names (distance <= 3) for an unknown token sequence.
pub fn suggest_commands(tokens: &[&str], specs: &[CommandSpec]) -> Vec<String> {
    let query_words: Vec<&str> = tokens
        .iter()
        .copied()
        .take_while(|t| !t.starts_with('-'))
        .take(3)
        .collect();
    if query_words.is_empty() {
        return Vec::new();
    }
    let query = query_words.join(" ").to_ascii_lowercase();
    let query_first = query_words[0].to_ascii_lowercase();

    let mut scored: Vec<(usize, String)> = Vec::new();
    for spec in specs {
        let primary = spec.primary_name();
        let d_full = levenshtein(&query, &primary.to_ascii_lowercase());
        let d_first = if query_words.len() == 1 {
            levenshtein(&query_first, &spec.path[0].to_ascii_lowercase())
        } else {
            usize::MAX
        };
        let best = d_full.min(d_first);
        let threshold = if primary.len() <= 5 { 2 } else { 3 };
        if best <= threshold {
            scored.push((best, primary.clone()));
        }
        for alias in spec.aliases {
            let alias_name = alias.join(" ");
            let d = levenshtein(&query, &alias_name.to_ascii_lowercase());
            if d <= 2 {
                scored.push((d, primary.clone()));
            }
        }
    }

    scored.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
    let mut out = Vec::new();
    for (_, name) in scored {
        if !out.contains(&name) {
            out.push(name);
        }
        if out.len() >= 3 {
            break;
        }
    }
    out
}
