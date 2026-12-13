// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 davdxpx igawa6

//! Re-exported `kit.toml` and `compat.toml` manifest parsers from `pnk-format`.

pub use pnk_format::manifest::*;

/// Compatibility and telemetry summary alias for [`CompatReport`].
pub type CompatInfo = CompatReport;
