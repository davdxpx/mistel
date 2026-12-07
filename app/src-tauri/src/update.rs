//! Updates of the app itself, from the `latest.json` of the newest app release on GitHub. An update
//! is only installed when its signature matches the update key's public half in `tauri.conf.json`
//! (`plugins.updater.pubkey`). While that is empty, updates are off and no request leaves the app.
//! How the key is made and used: `app/RELEASING.md`.

use std::sync::atomic::{AtomicBool, Ordering};

use serde::Serialize;
use tauri::{AppHandle, Runtime};
use tauri_plugin_updater::UpdaterExt;

/// What a check found.
#[derive(Debug, Serialize, PartialEq, Eq)]
#[serde(tag = "state", rename_all = "camelCase")]
pub enum UpdateState {
    /// This build has no update key: it never looks for updates.
    Off,
    /// The newest release is the one running.
    Current,
    /// A newer release is out.
    Available {
        version: String,
        notes: Option<String>,
    },
}

/// Whether a public key is set, so that updates are on.
fn key_set(pubkey: Option<&str>) -> bool {
    pubkey.is_some_and(|k| !k.trim().is_empty())
}

fn on<R: Runtime>(app: &AppHandle<R>) -> bool {
    let plugins = &app.config().plugins.0;
    key_set(
        plugins
            .get("updater")
            .and_then(|u| u.get("pubkey"))
            .and_then(|k| k.as_str()),
    )
}

/// Looks for a newer release.
pub async fn check<R: Runtime>(app: &AppHandle<R>) -> Result<UpdateState, String> {
    if !on(app) {
        return Ok(UpdateState::Off);
    }
    let found = app
        .updater()
        .map_err(|e| e.to_string())?
        .check()
        .await
        .map_err(|e| e.to_string())?;
    Ok(match found {
        None => UpdateState::Current,
        Some(u) => UpdateState::Available {
            version: u.version,
            notes: u.body,
        },
    })
}

/// An install going on: a second one is refused until it ends, also when it fails.
static INSTALLING: AtomicBool = AtomicBool::new(false);

struct Installing;

impl Installing {
    fn begin() -> Option<Installing> {
        (!INSTALLING.swap(true, Ordering::SeqCst)).then_some(Installing)
    }
}

impl Drop for Installing {
    fn drop(&mut self) {
        INSTALLING.store(false, Ordering::SeqCst);
    }
}

/// Downloads the newer release, checks its signature, installs it and starts it. On Windows the
/// installer ends this app itself; elsewhere the app restarts once the files are in place.
pub async fn install<R: Runtime>(app: AppHandle<R>) -> Result<(), String> {
    if !on(&app) {
        return Err("Updates are off in this build".into());
    }
    let _one = Installing::begin().ok_or("Mistel is installing the update already")?;
    let update = app
        .updater()
        .map_err(|e| e.to_string())?
        .check()
        .await
        .map_err(|e| e.to_string())?
        .ok_or("Mistel is up to date")?;
    update
        .download_and_install(|_, _| {}, || {})
        .await
        .map_err(|e| e.to_string())?;
    app.restart()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn off_without_a_key() {
        assert!(!key_set(None));
        assert!(!key_set(Some("")));
        assert!(!key_set(Some("  ")));
        assert!(key_set(Some(
            "dW50cnVzdGVkIGNvbW1lbnQ6IG1pbmlzaWduIHB1YmxpYyBrZXk"
        )));
    }

    #[test]
    fn review_one_install_at_a_time() {
        let first = Installing::begin().expect("the first install starts");
        assert!(Installing::begin().is_none(), "a second one waits");
        drop(first);
        assert!(
            Installing::begin().is_some(),
            "after the first ends, the next may start"
        );
    }

    #[test]
    fn the_interface_reads_the_state_by_name() {
        let json = |s: &UpdateState| serde_json::to_string(s).unwrap();
        assert_eq!(json(&UpdateState::Off), r#"{"state":"off"}"#);
        assert_eq!(json(&UpdateState::Current), r#"{"state":"current"}"#);
        assert_eq!(
            json(&UpdateState::Available {
                version: "0.2.0".into(),
                notes: None
            }),
            r#"{"state":"available","version":"0.2.0","notes":null}"#
        );
    }
}
