//! Shared runtime path and argument helpers for CLI command handlers.

use std::path::PathBuf;

use mistel_runtime::AppPaths;

/// Resolves Mistel config, data, and cache directories, honoring `MISTEL_CONFIG_DIR`,
/// `MISTEL_DATA_DIR`, and `MISTEL_CACHE_DIR` environment overrides for isolated test runs.
pub fn resolve_app_paths() -> AppPaths {
    let mut paths = AppPaths::resolve();
    if let Ok(v) = std::env::var("MISTEL_CONFIG_DIR") {
        if !v.trim().is_empty() {
            paths.config_dir = PathBuf::from(v);
        }
    }
    if let Ok(v) = std::env::var("MISTEL_DATA_DIR") {
        if !v.trim().is_empty() {
            paths.data_dir = PathBuf::from(v);
        }
    }
    if let Ok(v) = std::env::var("MISTEL_CACHE_DIR") {
        if !v.trim().is_empty() {
            paths.cache_dir = PathBuf::from(v);
        }
    }
    paths
}
