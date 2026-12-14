//! Embedded SVG brand marks and local SIL OFL font loader.

use std::borrow::Cow;
use std::path::{Path, PathBuf};

use gpui::{App, SharedString};

/// Mistletoe mark: two dark leaves and three white berries (for light/muted green backgrounds).
pub const LOGO_LIGHT_SVG: &[u8] = include_bytes!("../assets/mistel-logo.svg");

/// Mistletoe mark for deep olive dark sidebar backgrounds.
pub const LOGO_DARK_SVG: &[u8] = include_bytes!("../assets/mistel-logo-dark.svg");

/// Resolved font family names active in the UI.
#[derive(Debug, Clone)]
pub struct FontSet {
    pub sans: SharedString,
    pub mono: SharedString,
    pub bundled_sans_loaded: bool,
    pub bundled_mono_loaded: bool,
}

fn default_sans() -> &'static str {
    if cfg!(target_os = "windows") {
        "Segoe UI"
    } else if cfg!(target_os = "macos") {
        "Helvetica Neue"
    } else {
        "DejaVu Sans"
    }
}

fn default_mono() -> &'static str {
    if cfg!(target_os = "windows") {
        "Cascadia Mono"
    } else if cfg!(target_os = "macos") {
        "Menlo"
    } else {
        "DejaVu Sans Mono"
    }
}

fn candidate_font_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Ok(env_dir) = std::env::var("MISTEL_FONTS_DIR") {
        let trimmed = env_dir.trim();
        if !trimmed.is_empty() {
            dirs.push(PathBuf::from(trimmed));
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(parent) = exe.parent() {
            dirs.push(parent.join("fonts"));
        }
    }
    dirs.push(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(".fonts"));
    dirs
}

fn collect_font_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let is_font = path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|ext| ext.eq_ignore_ascii_case("ttf") || ext.eq_ignore_ascii_case("otf"));
        if is_font {
            out.push(path);
        }
    }
}

/// Loads bundled/local `.ttf` and `.otf` fonts when present, falling back to clean system
/// fonts so offline builds and tests always run cleanly.
pub fn load_local_fonts(cx: &App) -> FontSet {
    let mut files = Vec::new();
    for dir in candidate_font_dirs() {
        collect_font_files(&dir, &mut files);
    }

    let mut sans_loaded = false;
    let mut mono_loaded = false;
    let mut payloads: Vec<Cow<'static, [u8]>> = Vec::new();

    for path in &files {
        let lower = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase();
        if let Ok(bytes) = std::fs::read(path) {
            if lower.contains("familjen") {
                sans_loaded = true;
            }
            if lower.contains("ibmplexmono") || lower.contains("plexmono") {
                mono_loaded = true;
            }
            payloads.push(Cow::Owned(bytes));
        }
    }

    if !payloads.is_empty() {
        let _ = cx.text_system().add_fonts(payloads);
    }

    FontSet {
        sans: SharedString::from(if sans_loaded {
            "Familjen Grotesk"
        } else {
            default_sans()
        }),
        mono: SharedString::from(if mono_loaded {
            "IBM Plex Mono"
        } else {
            default_mono()
        }),
        bundled_sans_loaded: sans_loaded,
        bundled_mono_loaded: mono_loaded,
    }
}
