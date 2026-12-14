//! Shell completion script generator built directly from the command registry.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use super::spec::CommandSpec;

/// Generates shell completion scripts for `bash`, `zsh`, `fish`, or `powershell`.
pub fn generate_completion(shell: &str, specs: &[CommandSpec]) -> Result<String, String> {
    match shell.trim().to_ascii_lowercase().as_str() {
        "bash" => Ok(generate_bash(specs)),
        "zsh" => Ok(generate_zsh(specs)),
        "fish" => Ok(generate_fish(specs)),
        "powershell" | "pwsh" => Ok(generate_powershell(specs)),
        other => Err(format!(
            "unsupported shell '{other}' (expected bash, zsh, fish, or powershell)"
        )),
    }
}

fn collect_tree(specs: &[CommandSpec]) -> (BTreeSet<String>, BTreeMap<String, BTreeSet<String>>) {
    let mut roots = BTreeSet::new();
    let mut children: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for spec in specs {
        if let Some(&first) = spec.path.first() {
            roots.insert(first.to_string());
            if let Some(&second) = spec.path.get(1) {
                children
                    .entry(first.to_string())
                    .or_default()
                    .insert(second.to_string());
            }
        }
    }
    (roots, children)
}

fn collect_all_flags(specs: &[CommandSpec]) -> BTreeSet<String> {
    let mut flags = BTreeSet::from([
        "--format".to_string(),
        "--json".to_string(),
        "--color".to_string(),
        "--no-color".to_string(),
        "--quiet".to_string(),
        "--verbose".to_string(),
        "--cwd".to_string(),
        "--help".to_string(),
        "--version".to_string(),
    ]);
    for spec in specs {
        for flag in spec.flags {
            flags.insert(format!("--{}", flag.long));
        }
    }
    flags
}

fn generate_bash(specs: &[CommandSpec]) -> String {
    let (roots, children) = collect_tree(specs);
    let root_list: Vec<String> = roots.into_iter().collect();
    let flags: Vec<String> = collect_all_flags(specs).into_iter().collect();

    let mut cases = String::new();
    for (parent, subs) in &children {
        let sub_list: Vec<&str> = subs.iter().map(String::as_str).collect();
        let _ = writeln!(
            cases,
            "            {parent}) COMPREPLY=($(compgen -W \"{}\" -- \"$cur\")); return 0 ;;",
            sub_list.join(" ")
        );
    }

    format!(
        "# bash completion for mistel-cli\n\
_mistel_cli_completions() {{\n\
    local cur prev first\n\
    cur=\"${{COMP_WORDS[COMP_CWORD]}}\"\n\
    prev=\"${{COMP_WORDS[COMP_CWORD-1]}}\"\n\
    if [[ $COMP_CWORD -eq 1 ]]; then\n\
        COMPREPLY=($(compgen -W \"{} {}\" -- \"$cur\"))\n\
        return 0\n\
    fi\n\
    first=\"${{COMP_WORDS[1]}}\"\n\
    if [[ \"$cur\" == -* ]]; then\n\
        COMPREPLY=($(compgen -W \"{}\" -- \"$cur\"))\n\
        return 0\n\
    fi\n\
    if [[ $COMP_CWORD -eq 2 ]]; then\n\
        case \"$first\" in\n\
{cases}        esac\n\
    fi\n\
    COMPREPLY=($(compgen -f -- \"$cur\"))\n\
}}\n\
complete -F _mistel_cli_completions mistel-cli\n",
        root_list.join(" "),
        "--help --version --json --format",
        flags.join(" ")
    )
}

fn generate_zsh(specs: &[CommandSpec]) -> String {
    let (roots, children) = collect_tree(specs);
    let root_items: String = roots
        .iter()
        .map(|r| format!("'{r}'"))
        .collect::<Vec<_>>()
        .join(" ");

    let mut sub_cases = String::new();
    for (parent, subs) in &children {
        let items: String = subs
            .iter()
            .map(|s| format!("'{s}'"))
            .collect::<Vec<_>>()
            .join(" ");
        let _ = writeln!(sub_cases, "        {parent}) compadd -- {items} ;;");
    }

    format!(
        "#compdef mistel-cli\n\
_mistel_cli() {{\n\
    if (( CURRENT == 2 )); then\n\
        compadd -- {root_items}\n\
        return\n\
    fi\n\
    case \"$words[2]\" in\n\
{sub_cases}        *) _files ;;\n\
    esac\n\
}}\n\
_mistel_cli \"$@\"\n"
    )
}

fn generate_fish(specs: &[CommandSpec]) -> String {
    let mut out = String::from("# fish completion for mistel-cli\ncomplete -c mistel-cli -e\n");
    for (flag, desc) in [
        ("format", "Output format (table, json, ndjson)"),
        ("json", "Output JSON"),
        ("color", "Color mode (auto, always, never)"),
        ("no-color", "Disable ANSI color"),
        ("quiet", "Suppress hints"),
        ("verbose", "Extra diagnostics"),
        ("help", "Show help"),
    ] {
        let _ = writeln!(out, "complete -c mistel-cli -l {flag} -d '{desc}'");
    }

    for spec in specs {
        if spec.path.len() == 1 {
            let cmd = spec.path[0];
            let desc = spec.summary.replace('\'', "");
            let _ = writeln!(
                out,
                "complete -c mistel-cli -n '__fish_use_subcommand' -a '{cmd}' -d '{desc}'"
            );
        } else if spec.path.len() >= 2 {
            let parent = spec.path[0];
            let sub = spec.path[1];
            let desc = spec.summary.replace('\'', "");
            let _ = writeln!(
                out,
                "complete -c mistel-cli -n '__fish_seen_subcommand_from {parent}' -a '{sub}' -d '{desc}'"
            );
        }
    }
    out
}

fn generate_powershell(specs: &[CommandSpec]) -> String {
    let (roots, children) = collect_tree(specs);
    let root_list: Vec<String> = roots.into_iter().map(|r| format!("'{r}'")).collect();
    let flags: Vec<String> = collect_all_flags(specs)
        .into_iter()
        .map(|f| format!("'{f}'"))
        .collect();

    let mut child_map = String::from("    $subcommands = @{\n");
    for (parent, subs) in &children {
        let vals: Vec<String> = subs.iter().map(|s| format!("'{s}'")).collect();
        let _ = writeln!(child_map, "        '{parent}' = @({})", vals.join(", "));
    }
    child_map.push_str("    }\n");

    format!(
        "# PowerShell completion for mistel-cli\n\
Register-ArgumentCompleter -Native -CommandName mistel-cli, mistel-cli.exe -ScriptBlock {{\n\
    param($wordToComplete, $commandAst, $cursorPosition)\n\
    $roots = @({})\n\
    $flags = @({})\n\
{child_map}\n\
    $elements = $commandAst.CommandElements\n\
    $pos = @()\n\
    for ($i = 1; $i -lt $elements.Count; $i++) {{\n\
        $txt = $elements[$i].ToString()\n\
        if (-not $txt.StartsWith('-')) {{ $pos += $txt }}\n\
    }}\n\
    if ($wordToComplete.StartsWith('-')) {{\n\
        $candidates = $flags\n\
    }} elseif ($pos.Count -eq 0 -or ($pos.Count -eq 1 -and -not [string]::IsNullOrEmpty($wordToComplete))) {{\n\
        $candidates = $roots\n\
    }} elseif ($pos.Count -ge 1 -and $subcommands.ContainsKey($pos[0])) {{\n\
        $candidates = $subcommands[$pos[0]]\n\
    }} else {{\n\
        return\n\
    }}\n\
    $candidates | Where-Object {{ $_ -like \"$wordToComplete*\" }} | ForEach-Object {{\n\
        [System.Management.Automation.CompletionResult]::new($_, $_, 'ParameterValue', $_)\n\
    }}\n\
}}\n",
        root_list.join(", "),
        flags.join(", ")
    )
}
