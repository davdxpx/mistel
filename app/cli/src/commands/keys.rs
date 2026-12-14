//! Signing identity and trusted signer policy CLI commands.

use std::path::Path;
use std::process::ExitCode;

use mistel_core::agent::AgentContext;
use mistel_core::keystore::KeyInfo;
use mistel_core::trust::{read_key_file, TrustFile, Trusted};
use mistel_runtime::settings::{self, Settings, TrustedKey};
use serde_json::json;

use crate::cli::{
    exit_code, resolve_app_paths, ArgSpec, CommandSpec, FlagSpec, Group, Locality, EXIT_FAIL,
    EXIT_OK, EXIT_USAGE,
};
use crate::output::{
    print_blocks, print_error, print_json_value, Block, Cell, Column, OutputContext, Tone,
};

const KEYS_CREATE_FLAGS: &[FlagSpec] = &[FlagSpec::option(
    "name",
    None,
    "label",
    "Human-readable signer label (1 line, max 80 chars)",
)];

const TRUST_ADD_ARGS: &[ArgSpec] = &[ArgSpec::required(
    "pubkey-file-or-text",
    "Path to .pub or trust list TOML file, or inline base64/TOML public key",
)];

const TRUST_ADD_FLAGS: &[FlagSpec] = &[FlagSpec::option(
    "label",
    None,
    "name",
    "Optional label override (required for bare base64 public keys)",
)];

const TRUST_REVOKE_ARGS: &[ArgSpec] = &[ArgSpec::required(
    "key-id",
    "16-character signer key ID to remove or revoke",
)];

const TRUST_REVOKE_FLAGS: &[FlagSpec] = &[FlagSpec::flag(
    "block",
    "Also add the key ID to [[revoked]] so signatures from it are refused",
)];

pub fn specs() -> Vec<CommandSpec> {
    vec![
        CommandSpec {
            path: &["keys", "list"],
            aliases: &[],
            group: Group::Keys,
            summary: "List local signing identities (public metadata only)",
            description: "Reads public metadata from keys.toml in the Mistel config directory without exposing secret key material.",
            locality: Locality::Offline,
            args: &[],
            flags: &[],
            examples: &["mistel-cli keys list", "mistel-cli keys list --json"],
        },
        CommandSpec {
            path: &["keys", "create"],
            aliases: &[],
            group: Group::Keys,
            summary: "Create a new Ed25519 signing key in the OS keychain",
            description: "Generates a new signing keypair, stores the private seed in the OS keychain, and prints only public key metadata.",
            locality: Locality::Offline,
            args: &[],
            flags: KEYS_CREATE_FLAGS,
            examples: &[
                "mistel-cli keys create --name \"My Signing Key\"",
                "mistel-cli keys create --name \"Release CI\" --json",
            ],
        },
        CommandSpec {
            path: &["trust", "list"],
            aliases: &[],
            group: Group::Keys,
            summary: "List trusted author public keys and trust policy",
            description: "Shows trusted signer keys, revoked key IDs from trusted.toml, and trust_all_authors policy from settings.json.",
            locality: Locality::Offline,
            args: &[],
            flags: &[],
            examples: &["mistel-cli trust list", "mistel-cli trust list --json"],
        },
        CommandSpec {
            path: &["trust", "add"],
            aliases: &[],
            group: Group::Keys,
            summary: "Add a trusted author public key or trust list",
            description: "Imports an Ed25519 .pub file, mncf-keys/1 trust list file, or inline public key text into trusted.toml.",
            locality: Locality::Offline,
            args: TRUST_ADD_ARGS,
            flags: TRUST_ADD_FLAGS,
            examples: &[
                "mistel-cli trust add ./author.pub",
                "mistel-cli trust add 11qYAYKxCrfVS/7TyWQHOg7hcvPapiMlrwIaaPcHURo= --label \"Alice\"",
            ],
        },
        CommandSpec {
            path: &["trust", "revoke"],
            aliases: &[],
            group: Group::Keys,
            summary: "Remove a key from the trust list (optionally block it)",
            description: "Removes a key ID from trusted.toml, and with --block records it under [[revoked]] so packs signed by it are refused.",
            locality: Locality::Offline,
            args: TRUST_REVOKE_ARGS,
            flags: TRUST_REVOKE_FLAGS,
            examples: &[
                "mistel-cli trust revoke 0123456789abcdef",
                "mistel-cli trust revoke 0123456789abcdef --block",
            ],
        },
    ]
}

pub fn dispatch(
    path: &[&str],
    args: &[&str],
    _ctx: &AgentContext,
    out: &OutputContext,
) -> Option<ExitCode> {
    match path {
        ["keys", "list"] => Some(run_keys_list(args, out)),
        ["keys", "create"] => Some(run_keys_create(args, out)),
        ["trust", "list"] => Some(run_trust_list(args, out)),
        ["trust", "add"] => Some(run_trust_add(args, out)),
        ["trust", "revoke"] => Some(run_trust_revoke(args, out)),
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

fn run_keys_list(args: &[&str], out: &OutputContext) -> ExitCode {
    let mut as_json = false;
    for &arg in args {
        if arg == "--json" {
            as_json = true;
        } else {
            print_error(
                "keys list",
                &format!("unexpected argument {arg:?}"),
                None,
                out,
            );
            return exit_code(EXIT_USAGE);
        }
    }

    let paths = resolve_app_paths();
    let keys = match settings::app_keys(&paths.config_dir).list() {
        Ok(list) => list,
        Err(e) => {
            print_error("keys list", &e.to_string(), None, out);
            return exit_code(EXIT_FAIL);
        }
    };

    if out.is_machine() || as_json {
        let val = json!({ "keys": keys });
        print_json_value(&val, out);
    } else {
        render_keys_list(&keys, out);
    }

    exit_code(EXIT_OK)
}

fn render_keys_list(keys: &[KeyInfo], out: &OutputContext) {
    let rows = keys
        .iter()
        .map(|k| {
            let state_cell = match k.state.as_str() {
                "active" => Cell::ok(k.state.clone()),
                "handing-over" => Cell::info(k.state.clone()),
                "retired" => Cell::muted(k.state.clone()),
                _ => Cell::warn(k.state.clone()),
            };
            vec![
                Cell::accent(k.name.clone()),
                Cell::plain(k.key_id.clone()),
                state_cell,
                Cell::plain(k.created.clone()),
                Cell::muted(k.next.as_deref().unwrap_or("-").to_string()),
                Cell::muted(k.public.clone()),
            ]
        })
        .collect();

    let blocks = vec![
        Block::header_with_badge(
            "Signing Keys",
            None,
            format!("{} key(s)", keys.len()),
            Tone::Info,
        ),
        Block::Table {
            columns: vec![
                Column::new("Name"),
                Column::new("Key ID").priority(1),
                Column::new("State").priority(1),
                Column::new("Created").priority(2),
                Column::new("Next").priority(2),
                Column::new("Public Key").priority(3),
            ],
            rows,
            empty_message: Some(
                "No signing keys found. Create one with `mistel-cli keys create --name <label>`."
                    .to_string(),
            ),
        },
    ];
    print_blocks(&blocks, out);
}

fn run_keys_create(args: &[&str], out: &OutputContext) -> ExitCode {
    let mut name: Option<&str> = None;
    let mut as_json = false;
    let mut i = 0;

    while i < args.len() {
        let arg = args[i];
        if arg == "--json" {
            as_json = true;
            i += 1;
        } else if arg == "--name" {
            match require_next("keys create", arg, "<label>", args, &mut i, out) {
                Ok(v) => name = Some(v),
                Err(code) => return code,
            }
        } else {
            print_error(
                "keys create",
                &format!("unexpected argument {arg:?}"),
                None,
                out,
            );
            return exit_code(EXIT_USAGE);
        }
    }

    let Some(name) = name else {
        print_error("keys create", "missing --name <label>", None, out);
        return exit_code(EXIT_USAGE);
    };

    let paths = resolve_app_paths();
    let info = match settings::app_keys(&paths.config_dir).create(name) {
        Ok(k) => k,
        Err(e) => {
            print_error("keys create", &e.to_string(), None, out);
            return exit_code(EXIT_FAIL);
        }
    };

    if out.is_machine() || as_json {
        match serde_json::to_value(&info) {
            Ok(val) => print_json_value(&val, out),
            Err(e) => {
                print_error("keys create", &e.to_string(), None, out);
                return exit_code(EXIT_FAIL);
            }
        }
    } else {
        let blocks = vec![
            Block::header_with_badge(
                "Signing Key Created",
                Some(info.name.clone()),
                info.state.clone(),
                Tone::Ok,
            ),
            Block::Fields(vec![
                ("Name".to_string(), Cell::accent(info.name)),
                ("Key ID".to_string(), Cell::plain(info.key_id)),
                ("State".to_string(), Cell::ok(info.state)),
                ("Created".to_string(), Cell::plain(info.created)),
                ("Public Key".to_string(), Cell::muted(info.public)),
            ]),
            Block::hint("Private key material is stored in the OS keychain and is never printed."),
        ];
        print_blocks(&blocks, out);
    }

    exit_code(EXIT_OK)
}

fn run_trust_list(args: &[&str], out: &OutputContext) -> ExitCode {
    let mut as_json = false;
    for &arg in args {
        if arg == "--json" {
            as_json = true;
        } else {
            print_error(
                "trust list",
                &format!("unexpected argument {arg:?}"),
                None,
                out,
            );
            return exit_code(EXIT_USAGE);
        }
    }

    let paths = resolve_app_paths();
    let trusted = match TrustFile::new(&paths.config_dir).read() {
        Ok(t) => t,
        Err(e) => {
            print_error("trust list", &e.to_string(), None, out);
            return exit_code(EXIT_FAIL);
        }
    };
    let cfg = match settings::load(&paths.config_dir) {
        Ok(s) => s,
        Err(e) => {
            print_error("trust list", &e.to_string(), None, out);
            return exit_code(EXIT_FAIL);
        }
    };

    if out.is_machine() || as_json {
        let val = json!({
            "trustAllAuthors": cfg.trust_all_authors,
            "askUnknownKeys": cfg.ask_unknown_keys,
            "keys": trusted.keys,
            "revoked": trusted.revoked,
        });
        print_json_value(&val, out);
    } else {
        render_trust_list(&trusted, &cfg, out);
    }

    exit_code(EXIT_OK)
}

fn render_trust_list(trusted: &Trusted, cfg: &Settings, out: &OutputContext) {
    let (badge, tone) = if cfg.trust_all_authors {
        ("trust-all", Tone::Warn)
    } else {
        ("explicit", Tone::Ok)
    };

    let rows = trusted
        .keys
        .iter()
        .map(|k| {
            vec![
                Cell::accent(k.name.clone()),
                Cell::plain(k.key_id.clone()),
                Cell::muted(k.public.clone()),
            ]
        })
        .collect();

    let mut blocks = vec![
        Block::header_with_badge(
            "Trusted Signers",
            Some(format!("{} key(s)", trusted.keys.len())),
            badge,
            tone,
        ),
        Block::Fields(vec![
            (
                "Trust All Authors".to_string(),
                if cfg.trust_all_authors {
                    Cell::warn("yes")
                } else {
                    Cell::ok("no")
                },
            ),
            (
                "Ask Unknown Keys".to_string(),
                Cell::plain(if cfg.ask_unknown_keys { "yes" } else { "no" }),
            ),
            (
                "Trusted Keys".to_string(),
                Cell::info(trusted.keys.len().to_string()),
            ),
            (
                "Revoked IDs".to_string(),
                Cell::plain(trusted.revoked.len().to_string()),
            ),
        ]),
        Block::section("Trusted Keys"),
        Block::Table {
            columns: vec![
                Column::new("Name"),
                Column::new("Key ID").priority(1),
                Column::new("Public Key").priority(2),
            ],
            rows,
            empty_message: Some("No trusted signer keys configured.".to_string()),
        },
    ];

    if !trusted.revoked.is_empty() {
        blocks.push(Block::List {
            title: Some("Revoked Key IDs".to_string()),
            items: trusted
                .revoked
                .iter()
                .map(|id| Cell::err(id.clone()))
                .collect(),
        });
    }

    print_blocks(&blocks, out);
}

fn run_trust_add(args: &[&str], out: &OutputContext) -> ExitCode {
    let mut input: Option<&str> = None;
    let mut label: Option<&str> = None;
    let mut as_json = false;
    let mut i = 0;

    while i < args.len() {
        let arg = args[i];
        if arg == "--json" {
            as_json = true;
            i += 1;
        } else if arg == "--label" {
            match require_next("trust add", arg, "<name>", args, &mut i, out) {
                Ok(v) => label = Some(v),
                Err(code) => return code,
            }
        } else if arg.starts_with('-') || input.is_some() {
            print_error(
                "trust add",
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
        print_error("trust add", "missing <pubkey-file-or-text>", None, out);
        return exit_code(EXIT_USAGE);
    };

    let input_path = Path::new(input);
    if input_path.is_dir() {
        print_error(
            "trust add",
            &format!(
                "{} is a directory; expected a public key file or text",
                input_path.display()
            ),
            None,
            out,
        );
        return exit_code(EXIT_USAGE);
    }

    let file_text = if input_path.is_file() {
        match read_key_file(input_path) {
            Ok(t) => Some(t),
            Err(e) => {
                print_error("trust add", &e.to_string(), None, out);
                return exit_code(EXIT_FAIL);
            }
        }
    } else {
        None
    };
    let text: &str = file_text.as_deref().map_or(input, |v| v);

    let paths = resolve_app_paths();
    let app_keys = settings::app_keys(&paths.config_dir);
    let trust_file = TrustFile::new(&paths.config_dir);

    let added = match settings::trust_add(&app_keys, &trust_file, text, label) {
        Ok(list) => list,
        Err(e) => {
            print_error("trust add", &e.to_string(), None, out);
            return exit_code(EXIT_FAIL);
        }
    };

    if out.is_machine() || as_json {
        let val = json!({ "added": added });
        print_json_value(&val, out);
    } else {
        render_trust_added(&added, out);
    }

    exit_code(EXIT_OK)
}

fn render_trust_added(added: &[TrustedKey], out: &OutputContext) {
    let rows = added
        .iter()
        .map(|k| {
            vec![
                Cell::ok(k.name.clone()),
                Cell::plain(k.key_id.clone()),
                Cell::muted(k.public.clone()),
            ]
        })
        .collect();

    let mut blocks = vec![
        Block::header_with_badge(
            "Trusted Signer Added",
            None,
            format!("{} added", added.len()),
            Tone::Ok,
        ),
        Block::Table {
            columns: vec![
                Column::new("Name"),
                Column::new("Key ID").priority(1),
                Column::new("Public Key").priority(2),
            ],
            rows,
            empty_message: Some(
                "No new keys added (already trusted or revocation list updated).".to_string(),
            ),
        },
    ];
    if added.is_empty() {
        blocks.push(Block::hint(
            "Existing trusted keys keep their original labels in trusted.toml.",
        ));
    }
    print_blocks(&blocks, out);
}

fn run_trust_revoke(args: &[&str], out: &OutputContext) -> ExitCode {
    let mut kid: Option<&str> = None;
    let mut block = false;
    let mut as_json = false;

    for &arg in args {
        if arg == "--json" {
            as_json = true;
        } else if arg == "--block" {
            block = true;
        } else if arg.starts_with('-') || kid.is_some() {
            print_error(
                "trust revoke",
                &format!("unexpected argument {arg:?}"),
                None,
                out,
            );
            return exit_code(EXIT_USAGE);
        } else {
            kid = Some(arg);
        }
    }

    let Some(kid) = kid else {
        print_error("trust revoke", "missing <key-id>", None, out);
        return exit_code(EXIT_USAGE);
    };

    let paths = resolve_app_paths();
    let trust_file = TrustFile::new(&paths.config_dir);

    let removed = if block {
        let was_present = trust_file.remove(kid).is_ok();
        if let Err(e) = trust_file.add_revoked(&[kid.to_string()]) {
            print_error("trust revoke", &e.to_string(), None, out);
            return exit_code(EXIT_FAIL);
        }
        was_present
    } else {
        match trust_file.remove(kid) {
            Ok(()) => true,
            Err(e) => {
                print_error("trust revoke", &e.to_string(), None, out);
                return exit_code(EXIT_FAIL);
            }
        }
    };

    if out.is_machine() || as_json {
        let val = json!({
            "keyId": kid,
            "removed": removed,
            "revoked": block,
        });
        print_json_value(&val, out);
    } else {
        let badge = if block { "revoked" } else { "removed" };
        let blocks = vec![
            Block::header_with_badge(
                "Trust Key Updated",
                Some(kid.to_string()),
                badge,
                Tone::Warn,
            ),
            Block::Fields(vec![
                ("Key ID".to_string(), Cell::plain(kid.to_string())),
                (
                    "Removed From Trusted".to_string(),
                    Cell::plain(if removed { "yes" } else { "no" }),
                ),
                (
                    "Added To Revoked List".to_string(),
                    Cell::plain(if block { "yes" } else { "no" }),
                ),
            ]),
        ];
        print_blocks(&blocks, out);
    }

    exit_code(EXIT_OK)
}
