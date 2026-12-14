//! Standard per-OS configuration, data, and cache paths for Mistel.

use std::path::{Path, PathBuf};

/// Application directory ID matching Mistel's existing desktop identifier.
pub const APP_IDENTIFIER: &str = "io.github.davdxpx.mistel";

/// Resolved config, data, and cache directories for Mistel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppPaths {
    pub config_dir: PathBuf,
    pub data_dir: PathBuf,
    pub cache_dir: PathBuf,
}

impl AppPaths {
    /// Resolves OS-standard Mistel directories, falling back to a local `.mistel` folder if
    /// platform directories are unavailable.
    pub fn resolve() -> AppPaths {
        let config_dir = dirs::config_dir()
            .map(|d| d.join(APP_IDENTIFIER))
            .unwrap_or_else(|| PathBuf::from(".mistel/config"));
        let data_dir = dirs::data_local_dir()
            .or_else(dirs::data_dir)
            .map(|d| d.join(APP_IDENTIFIER))
            .unwrap_or_else(|| PathBuf::from(".mistel/data"));
        let cache_dir = dirs::cache_dir()
            .map(|d| d.join(APP_IDENTIFIER))
            .unwrap_or_else(|| PathBuf::from(".mistel/cache"));
        AppPaths {
            config_dir,
            data_dir,
            cache_dir,
        }
    }

    /// Creates isolated config, data, and cache subdirectories under `root` for tests.
    pub fn from_root(root: &Path) -> AppPaths {
        AppPaths {
            config_dir: root.join("config"),
            data_dir: root.join("data"),
            cache_dir: root.join("cache"),
        }
    }

    /// Ensures all three directories exist on disk.
    pub fn ensure_dirs(&self) -> std::io::Result<()> {
        std::fs::create_dir_all(&self.config_dir)?;
        std::fs::create_dir_all(&self.data_dir)?;
        std::fs::create_dir_all(&self.cache_dir)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn from_root_separates_config_data_and_cache() {
        let root = std::env::temp_dir().join(format!("mistel-paths-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let paths = AppPaths::from_root(&root);
        assert_eq!(paths.config_dir, root.join("config"));
        assert_eq!(paths.data_dir, root.join("data"));
        assert_eq!(paths.cache_dir, root.join("cache"));
        paths.ensure_dirs().unwrap();
        assert!(paths.config_dir.is_dir());
        assert!(paths.data_dir.is_dir());
        assert!(paths.cache_dir.is_dir());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn resolve_uses_app_identifier() {
        let p = AppPaths::resolve();
        assert!(p.config_dir.ends_with(APP_IDENTIFIER) || p.config_dir.ends_with("config"));
        assert!(p.data_dir.ends_with(APP_IDENTIFIER) || p.data_dir.ends_with("data"));
        assert!(p.cache_dir.ends_with(APP_IDENTIFIER) || p.cache_dir.ends_with("cache"));
    }
}
