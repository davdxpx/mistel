//! Modular CLI framework: exit codes, registry specs, global arg parser, help, and completion.

pub mod args;
pub mod completion;
pub mod exit;
pub mod help;
pub mod helpers;
pub mod spec;

pub use args::{levenshtein, parse_global_args, suggest_commands, GlobalOpts};
pub use completion::generate_completion;
pub use exit::{exit_code, EXIT_FAIL, EXIT_OK, EXIT_POLICY, EXIT_PREREQ, EXIT_USAGE};
pub use help::{render_command_help, render_group_help, render_root_help};
pub use helpers::resolve_app_paths;
pub use spec::{ArgSpec, CommandSpec, FlagKind, FlagSpec, Group, Locality};
