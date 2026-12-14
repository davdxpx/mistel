//! Deterministic semantic exit codes for `mistel-cli`.

use std::process::ExitCode;

/// Command succeeded cleanly.
pub const EXIT_OK: u8 = 0;
/// Runtime, verification, I/O, or operation failure.
pub const EXIT_FAIL: u8 = 1;
/// Invalid CLI arguments, unknown command, or usage error.
pub const EXIT_USAGE: u8 = 2;
/// Security, trust, signature, or zero-game-data policy refusal.
pub const EXIT_POLICY: u8 = 3;
/// Missing external prerequisite (ADB, managed toolchain, or engine checkout).
pub const EXIT_PREREQ: u8 = 4;

pub fn exit_code(code: u8) -> ExitCode {
    ExitCode::from(code)
}
