//! Cheat files and packs the system hands to Mistel: a double click, "Open with", a file dropped on
//! the program. Only one Mistel runs: a second start passes its files to the window that is open and
//! ends (`tauri-plugin-single-instance`).

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use tauri::{AppHandle, Emitter, Manager, Runtime};

/// The event that tells the interface to take the files with `opened_files`.
pub const EVENT: &str = "files-opened";

/// The files waiting for the interface to open them.
#[derive(Debug, Default)]
pub struct Opened(Mutex<Vec<PathBuf>>);

impl Opened {
    pub fn new(files: Vec<PathBuf>) -> Self {
        Self(Mutex::new(files))
    }

    /// Hands the waiting files over, once.
    pub fn take(&self) -> Vec<PathBuf> {
        std::mem::take(&mut *self.0.lock().unwrap_or_else(|e| e.into_inner()))
    }

    fn add(&self, files: Vec<PathBuf>) {
        self.0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .extend(files);
    }
}

/// The `.mncf` and `.mncp` files among a start's arguments (without the program itself), made
/// absolute against the folder the start came from. Other arguments are left alone.
pub fn files_in<A: Into<PathBuf>>(args: impl IntoIterator<Item = A>, cwd: &Path) -> Vec<PathBuf> {
    args.into_iter()
        .map(Into::into)
        .filter(|p: &PathBuf| {
            p.extension()
                .and_then(OsStr::to_str)
                .is_some_and(|e| e.eq_ignore_ascii_case("mncf") || e.eq_ignore_ascii_case("mncp"))
        })
        .map(|p| cwd.join(p))
        .collect()
}

/// A second start: its files go to this window, which comes to the front.
pub fn second_start<R: Runtime>(app: &AppHandle<R>, argv: Vec<String>, cwd: String) {
    let files = files_in(argv.into_iter().skip(1), Path::new(&cwd));
    if !files.is_empty() {
        app.state::<Opened>().add(files);
        let _ = app.emit(EVENT, ());
    }
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_cheat_files_and_packs_and_makes_them_absolute() {
        let cwd = std::env::temp_dir();
        let abs = cwd.join("games").join("lumen-drift.mncf");
        let files = files_in(
            [
                "favourites.MNCP",
                "--flag",
                "notes.txt",
                "lumen",
                abs.to_str().unwrap(),
            ],
            &cwd,
        );
        assert_eq!(files, vec![cwd.join("favourites.MNCP"), abs]);
    }

    #[test]
    fn hands_files_over_once() {
        let opened = Opened::new(vec![PathBuf::from("a.mncf")]);
        opened.add(vec![PathBuf::from("b.mncp")]);
        assert_eq!(
            opened.take(),
            vec![PathBuf::from("a.mncf"), PathBuf::from("b.mncp")]
        );
        assert!(opened.take().is_empty());
    }
}
