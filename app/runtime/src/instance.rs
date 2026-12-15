//! Single-instance IPC handoff (`instance.lock`) and open-tabs session persistence.
//!
//! Uses a local loopback listener authenticated by a per-process random hex token stored in
//! `<data_dir>/instance.lock` (`"<port> <token>"`). Double-clicking additional `.mncf`, `.mncp`,
//! or `.pnk` files forwards their paths to the active Mistel window and exits the second launch.

use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Arc};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use mistel_core::error::write_atomic;
use serde::{Deserialize, Serialize};

const LOCK_FILE: &str = "instance.lock";
const TABS_FILE: &str = "open_tabs.json";

static TOKEN_SEQ: AtomicU64 = AtomicU64::new(1);

#[derive(Debug, Default, Serialize, Deserialize)]
struct OpenTabsSession {
    #[serde(default)]
    tabs: Vec<String>,
}

/// Active single-instance listener guard; removes `instance.lock` when dropped.
pub struct InstanceGuard {
    lock_path: PathBuf,
    token: String,
    stop: Arc<AtomicBool>,
}

impl Drop for InstanceGuard {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Ok(text) = fs::read_to_string(&self.lock_path) {
            if text.contains(&self.token) {
                let _ = fs::remove_file(&self.lock_path);
            }
        }
    }
}

fn generate_token() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0);
    let pid = u64::from(std::process::id());
    let seq = TOKEN_SEQ.fetch_add(1, Ordering::Relaxed);
    let mixed = nanos ^ (pid.wrapping_mul(0x9E37_79B9_7F4A_7C15)) ^ seq.rotate_left(17);
    format!("{mixed:016x}{seq:08x}")
}

fn parse_lock_text(raw: &str) -> Option<(u16, String)> {
    let mut parts = raw.split_whitespace();
    let port: u16 = parts.next()?.parse().ok()?;
    let token = parts.next()?.to_string();
    if token.is_empty() {
        return None;
    }
    Some((port, token))
}

/// Tries to deliver `paths` to an already-running Mistel instance via `<data_dir>/instance.lock`.
/// Returns `true` when the active instance acknowledged the handoff with `OK`.
pub fn try_handoff_to_running(data_dir: &Path, paths: &[PathBuf]) -> bool {
    let lock_path = data_dir.join(LOCK_FILE);
    let Ok(raw) = fs::read_to_string(&lock_path) else {
        return false;
    };
    let Some((port, token)) = parse_lock_text(&raw) else {
        return false;
    };

    let addr: SocketAddr = ([127, 0, 0, 1], port).into();
    let Ok(mut stream) = TcpStream::connect_timeout(&addr, Duration::from_millis(300)) else {
        return false;
    };
    let _ = stream.set_read_timeout(Some(Duration::from_millis(800)));
    let _ = stream.set_write_timeout(Some(Duration::from_millis(800)));

    let mut payload = format!("AUTH {token}\n");
    for p in paths {
        let s = p.to_string_lossy().replace(['\r', '\n'], "");
        if !s.is_empty() {
            payload.push_str("OPEN ");
            payload.push_str(&s);
            payload.push('\n');
        }
    }
    payload.push_str("END\n");

    if stream.write_all(payload.as_bytes()).is_err() || stream.flush().is_err() {
        return false;
    }

    let mut line = String::new();
    let mut reader = BufReader::new(stream);
    if reader.read_line(&mut line).is_err() {
        return false;
    }
    line.trim().starts_with("OK")
}

/// Starts a loopback IPC listener for secondary launches and returns its guard and path receiver.
pub fn start_instance_listener(
    data_dir: &Path,
) -> Result<(InstanceGuard, mpsc::Receiver<Vec<PathBuf>>), String> {
    fs::create_dir_all(data_dir).map_err(|e| format!("Could not prepare data dir: {e}"))?;

    let listener = TcpListener::bind(("127.0.0.1", 0))
        .map_err(|e| format!("Could not bind single-instance socket: {e}"))?;
    listener
        .set_nonblocking(true)
        .map_err(|e| format!("Could not configure single-instance socket: {e}"))?;

    let port = listener
        .local_addr()
        .map_err(|e| format!("Could not inspect single-instance port: {e}"))?
        .port();
    let token = generate_token();
    let lock_path = data_dir.join(LOCK_FILE);
    write_atomic(&lock_path, format!("{port} {token}\n").as_bytes())
        .map_err(|e| format!("Could not write instance.lock: {e}"))?;

    let (tx, rx) = mpsc::channel::<Vec<PathBuf>>();
    let stop = Arc::new(AtomicBool::new(false));
    let stop_bg = Arc::clone(&stop);
    let expected_token = token.clone();

    thread::spawn(move || {
        while !stop_bg.load(Ordering::Relaxed) {
            match listener.accept() {
                Ok((mut stream, _)) => {
                    let _ = stream.set_nonblocking(false);
                    let _ = stream.set_read_timeout(Some(Duration::from_millis(800)));
                    let _ = stream.set_write_timeout(Some(Duration::from_millis(800)));

                    let Ok(reader_stream) = stream.try_clone() else {
                        continue;
                    };
                    let mut reader = BufReader::new(reader_stream);
                    let mut auth_line = String::new();
                    if reader.read_line(&mut auth_line).is_err() {
                        continue;
                    }
                    let supplied = auth_line.trim_end_matches(['\r', '\n']);
                    if supplied != format!("AUTH {expected_token}") {
                        let _ = stream.write_all(b"ERR unauthorized\n");
                        let _ = stream.flush();
                        continue;
                    }

                    let mut received = Vec::new();
                    let mut ended = false;
                    let mut buf = String::new();
                    while !ended {
                        buf.clear();
                        match reader.read_line(&mut buf) {
                            Ok(0) | Err(_) => break,
                            Ok(_) => {
                                let line = buf.trim_end_matches(['\r', '\n']);
                                if line == "END" {
                                    ended = true;
                                } else if let Some(rest) = line.strip_prefix("OPEN ") {
                                    if !rest.trim().is_empty() {
                                        received.push(PathBuf::from(rest));
                                    }
                                }
                            }
                        }
                    }

                    if ended {
                        if !received.is_empty() {
                            let _ = tx.send(received);
                        }
                        let _ = stream.write_all(b"OK\n");
                        let _ = stream.flush();
                    }
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    thread::sleep(Duration::from_millis(50));
                }
                Err(_) => break,
            }
        }
    });

    Ok((
        InstanceGuard {
            lock_path,
            token,
            stop,
        },
        rx,
    ))
}

/// Saves currently open file-backed tabs atomically into `<data_dir>/open_tabs.json`.
pub fn save_open_tabs(data_dir: &Path, paths: &[PathBuf]) {
    if fs::create_dir_all(data_dir).is_err() {
        return;
    }
    let session = OpenTabsSession {
        tabs: paths
            .iter()
            .filter_map(|p| {
                let s = p.to_string_lossy().into_owned();
                (!s.trim().is_empty()).then_some(s)
            })
            .collect(),
    };
    if let Ok(mut json) = serde_json::to_string_pretty(&session) {
        json.push('\n');
        let _ = write_atomic(&data_dir.join(TABS_FILE), json.as_bytes());
    }
}

/// Restores saved file-backed tab paths that still exist on disk.
pub fn load_open_tabs(data_dir: &Path) -> Vec<PathBuf> {
    let Ok(raw) = fs::read_to_string(data_dir.join(TABS_FILE)) else {
        return Vec::new();
    };
    let Ok(session) = serde_json::from_str::<OpenTabsSession>(&raw) else {
        return Vec::new();
    };
    session
        .tabs
        .into_iter()
        .map(PathBuf::from)
        .filter(|p| p.is_file())
        .collect()
}

/// Returns `true` on Windows when the CLI binary owns its own transient console window (e.g.
/// double-clicked, launched from an older `0.2.0` shortcut, or relaunched by an older updater).
pub fn is_sole_console_process() -> bool {
    #[cfg(windows)]
    {
        use std::io::IsTerminal;
        use windows_sys::Win32::System::Console::GetConsoleProcessList;
        if !std::io::stdin().is_terminal() || !std::io::stdout().is_terminal() {
            return false;
        }
        let mut pids = [0u32; 4];
        let count = unsafe { GetConsoleProcessList(pids.as_mut_ptr(), pids.len() as u32) };
        count == 1
    }
    #[cfg(not(windows))]
    {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!(
            "mistel-instance-{name}-{}-{}",
            std::process::id(),
            TOKEN_SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&p);
        fs::create_dir_all(&p).unwrap();
        p
    }

    #[test]
    fn single_instance_handoff_delivers_paths_and_rejects_wrong_token() {
        let dir = temp_dir("handoff");
        assert!(!try_handoff_to_running(&dir, &[PathBuf::from("a.mncf")]));

        let (guard, rx) = start_instance_listener(&dir).expect("listener starts");
        let target = dir.join("sample.mncf");
        assert!(try_handoff_to_running(&dir, std::slice::from_ref(&target)));

        let got = rx
            .recv_timeout(Duration::from_secs(2))
            .expect("receives handoff paths");
        assert_eq!(got, vec![target]);

        // Wrong token must be rejected without forwarding paths
        let raw = fs::read_to_string(dir.join(LOCK_FILE)).unwrap();
        let (port, _) = parse_lock_text(&raw).unwrap();
        let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
        s.write_all(b"AUTH deadbeef\nOPEN sneaky.mncf\nEND\n")
            .unwrap();
        let mut resp = String::new();
        BufReader::new(s).read_line(&mut resp).unwrap();
        assert!(resp.starts_with("ERR"));
        assert!(rx.try_recv().is_err());

        drop(guard);
        assert!(!dir.join(LOCK_FILE).exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn open_tabs_roundtrip_persists_existing_files() {
        let dir = temp_dir("tabs");
        let existing = dir.join("live.mncf");
        fs::write(&existing, "format = \"mncf/1\"\n").unwrap();
        let missing = dir.join("gone.mncf");

        save_open_tabs(&dir, &[existing.clone(), missing]);
        let loaded = load_open_tabs(&dir);
        assert_eq!(loaded, vec![existing]);
        let _ = fs::remove_dir_all(&dir);
    }
}
