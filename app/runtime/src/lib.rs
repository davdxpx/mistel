//! Tauri-free OS runtime for Mistel: standard app paths, settings persistence, Android ADB
//! device handling, managed toolchain provisioning, universal recompilation engine registry,
//! native app updater, and contributor/license metadata.

pub mod credits;
pub mod device;
pub mod engines;
pub mod paths;
pub mod settings;
pub mod toolchain;
pub mod updater;

pub use paths::AppPaths;
pub use settings::{
    AppMode, DarkLeafStyle, Density, MotionMode, Settings, ThemeMode, UpdateChannel, UpdateSchedule,
};
