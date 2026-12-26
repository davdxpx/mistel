//! adb from Rust: finding the program, running it with a time limit, and reading what `adb devices -l`,
//! `adb mdns services` and a device's own properties say. The interface never calls adb itself.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::Serialize;

/// What one adb call gave back.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Out {
    pub ok: bool,
    pub stdout: Vec<u8>,
    pub stderr: String,
}

impl Out {
    /// Standard output as text, with the `\r\n` an `adb shell` pty writes made `\n`.
    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.stdout).replace("\r\n", "\n")
    }

    /// Why the call failed, in adb's own words where it gave any.
    pub fn why(&self) -> String {
        let e = self.stderr.trim();
        let o = self.text();
        let w = if e.is_empty() { o.trim() } else { e };
        if w.is_empty() {
            "adb gave no reason".into()
        } else {
            w.lines().last().unwrap_or(w).trim().to_string()
        }
    }
}

/// One way to run adb. The app runs the real program; the tests run made-up answers.
pub trait Adb: Send + Sync {
    /// Runs adb with these arguments, `input` on its standard input, stopped after `limit`.
    fn run(&self, args: &[&str], input: Option<&[u8]>, limit: Duration) -> Result<Out, String>;
}

/// The adb program on this computer.
pub struct Program(pub PathBuf);

/// Calls that only read: a slow adb server start (its first call) still fits.
pub const SHORT: Duration = Duration::from_secs(12);
/// Calls that wait for the app on the device to answer.
pub const LONG: Duration = Duration::from_secs(30);
/// Short limit for `adb mdns services` so slow or missing mDNS on Windows never stalls polling.
pub const MDNS_TIMEOUT: Duration = Duration::from_secs(3);
/// TCP port used when switching a USB device to Wi-Fi debugging via `adb tcpip`.
pub const TCPIP_PORT: u16 = 5555;

impl Program {
    /// The command, without a console window on Windows (the app is a window program).
    pub fn command(&self, args: &[&str]) -> Command {
        let mut c = Command::new(&self.0);
        c.args(args);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            c.creation_flags(CREATE_NO_WINDOW);
        }
        c
    }
}

const PIPE_DRAIN_GRACE: Duration = Duration::from_millis(250);

struct PipeCollector {
    buf: Arc<Mutex<Vec<u8>>>,
    done: Arc<AtomicBool>,
    handle: Option<std::thread::JoinHandle<()>>,
}

impl PipeCollector {
    fn spawn<R: Read + Send + 'static>(mut reader: R) -> Self {
        let buf = Arc::new(Mutex::new(Vec::new()));
        let done = Arc::new(AtomicBool::new(false));
        let buf_bg = Arc::clone(&buf);
        let done_bg = Arc::clone(&done);
        let handle = std::thread::spawn(move || {
            let mut chunk = [0u8; 4096];
            loop {
                match reader.read(&mut chunk) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        if let Ok(mut guard) = buf_bg.lock() {
                            guard.extend_from_slice(&chunk[..n]);
                        }
                    }
                }
            }
            done_bg.store(true, Ordering::Release);
        });
        Self {
            buf,
            done,
            handle: Some(handle),
        }
    }

    fn is_done(&self) -> bool {
        self.done.load(Ordering::Acquire)
    }

    fn take_output(mut self) -> Vec<u8> {
        if self.is_done() {
            if let Some(handle) = self.handle.take() {
                let _ = handle.join();
            }
        } else {
            // A detached grandchild (for example adb fork-server on Windows) may keep the write end open.
            drop(self.handle.take());
        }
        self.buf.lock().map(|g| g.clone()).unwrap_or_default()
    }
}

fn drain_pipes(out: PipeCollector, err: PipeCollector, grace: Duration) -> (Vec<u8>, Vec<u8>) {
    let deadline = Instant::now() + grace;
    while (!out.is_done() || !err.is_done()) && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(5));
    }
    (out.take_output(), err.take_output())
}

impl Adb for Program {
    fn run(&self, args: &[&str], input: Option<&[u8]>, limit: Duration) -> Result<Out, String> {
        let mut child = self
            .command(args)
            .stdin(if input.is_some() {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| format!("adb could not start: {e}"))?;
        // the input goes in beside the wait: a child that does not read it must not hold up the time limit
        let mut writer = match (input, child.stdin.take()) {
            (Some(data), Some(mut stdin)) => {
                let data = data.to_vec();
                Some(std::thread::spawn(move || {
                    stdin.write_all(&data).map_err(|e| e.to_string())
                }))
            }
            _ => None,
        };
        let out_collector = PipeCollector::spawn(child.stdout.take().expect("piped"));
        let err_collector = PipeCollector::spawn(child.stderr.take().expect("piped"));
        let end = Instant::now() + limit;
        let status = loop {
            if writer.as_ref().is_some_and(|w| w.is_finished()) {
                if let Some(Ok(Err(e))) = writer.take().map(|w| w.join()) {
                    // the input did not go in whole (a broken pipe): what adb does with half of it is no answer
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(format!("adb took no input: {e}"));
                }
            }
            match child.try_wait().map_err(|e| e.to_string())? {
                Some(s) => break s,
                None if Instant::now() >= end => {
                    let _ = child.kill();
                    let _ = child.wait();
                    // a writer still blocked (a grandchild may hold the pipe) ends on its own once the pipe closes
                    drop(writer.take());
                    return Err(format!(
                        "adb did not answer within {} s (adb {})",
                        limit.as_secs(),
                        args.join(" ")
                    ));
                }
                None => std::thread::sleep(Duration::from_millis(15)),
            }
        };
        if let Some(Ok(Err(e))) = writer.take().map(|w| w.join()) {
            return Err(format!("adb took no input: {e}"));
        }
        let (stdout, stderr_bytes) = drain_pipes(out_collector, err_collector, PIPE_DRAIN_GRACE);
        Ok(Out {
            ok: status.success(),
            stdout,
            stderr: String::from_utf8_lossy(&stderr_bytes).into_owned(),
        })
    }
}

fn push_candidate(places: &mut Vec<PathBuf>, raw: &str, exe: &str) {
    let trimmed = raw.trim().trim_matches(|c| c == '"' || c == '\'').trim();
    if trimmed.is_empty() {
        return;
    }
    let p = PathBuf::from(trimmed);
    places.push(p.clone());
    if p.file_name()
        .and_then(|n| n.to_str())
        .is_none_or(|n| !n.eq_ignore_ascii_case(exe))
    {
        places.push(p.join(exe));
    }
}

/// Where adb is, or every place that was looked at.
///
/// In this order: the program or folder the player chose, `MISTEL_ADB`, Mistel's managed platform-tools folder,
/// `ANDROID_HOME` and `ANDROID_SDK_ROOT`, every folder of `PATH`, then common SDK and tool folders.
pub fn find(
    chosen: Option<&Path>,
    managed_dir: Option<&Path>,
    env: &dyn Fn(&str) -> Option<String>,
    is_file: &dyn Fn(&Path) -> bool,
) -> Result<PathBuf, Vec<String>> {
    let exe = if cfg!(windows) { "adb.exe" } else { "adb" };
    let mut places: Vec<PathBuf> = Vec::new();
    if let Some(c) = chosen {
        push_candidate(&mut places, &c.to_string_lossy(), exe);
    }
    if let Some(p) = env("MISTEL_ADB") {
        push_candidate(&mut places, &p, exe);
    }
    if let Some(dir) = managed_dir {
        places.push(dir.join(exe));
    }
    for k in ["ANDROID_HOME", "ANDROID_SDK_ROOT"] {
        if let Some(p) = env(k) {
            let trimmed = p.trim();
            if !trimmed.is_empty() {
                places.push(Path::new(trimmed).join("platform-tools").join(exe));
            }
        }
    }
    if let Some(path) = env("PATH") {
        places.extend(
            std::env::split_paths(&path)
                .filter(|d| !d.as_os_str().is_empty())
                .map(|d| d.join(exe)),
        );
    }
    if cfg!(windows) {
        if let Some(l) = env("LOCALAPPDATA") {
            let l = l.trim();
            if !l.is_empty() {
                places.push(
                    Path::new(l)
                        .join("Android")
                        .join("Sdk")
                        .join("platform-tools")
                        .join(exe),
                );
                places.push(
                    Path::new(l)
                        .join("Microsoft")
                        .join("WinGet")
                        .join("Links")
                        .join(exe),
                );
            }
        }
        if let Some(u) = env("USERPROFILE") {
            let u = u.trim();
            if !u.is_empty() {
                places.push(Path::new(u).join("platform-tools").join(exe));
                places.push(Path::new(u).join("scoop").join("shims").join(exe));
            }
        }
        places.push(Path::new("C:\\platform-tools").join(exe));
    } else {
        if let Some(h) = env("HOME") {
            let h = h.trim();
            if !h.is_empty() {
                places.push(
                    Path::new(h)
                        .join("Android")
                        .join("Sdk")
                        .join("platform-tools")
                        .join(exe),
                );
                places.push(Path::new(h).join("platform-tools").join(exe));
            }
        }
        places.push(Path::new("/usr/bin").join(exe));
        places.push(Path::new("/usr/local/bin").join(exe));
    }
    match places.iter().find(|p| is_file(p)) {
        Some(p) => Ok(p.clone()),
        None => {
            let mut looked: Vec<String> = Vec::new();
            for p in places {
                let s = p.display().to_string();
                if !looked.contains(&s) {
                    looked.push(s);
                }
            }
            Err(looked)
        }
    }
}

/// Reads the installed adb version (`35.0.2` etc.) from `adb version`.
pub fn parse_version(text: &str) -> Option<String> {
    for line in text.lines() {
        let line = line.trim();
        if let Some(rest) = line.strip_prefix("Version ") {
            let token = rest.split_whitespace().next().unwrap_or("");
            let ver = token.split('-').next().unwrap_or("").trim();
            if ver.chars().next().is_some_and(|c| c.is_ascii_digit()) {
                return Some(ver.to_string());
            }
        }
    }
    for line in text.lines() {
        let line = line.trim();
        if let Some(rest) = line.strip_prefix("Android Debug Bridge version ") {
            let ver = rest.split_whitespace().next().unwrap_or("").trim();
            if ver.chars().next().is_some_and(|c| c.is_ascii_digit()) {
                return Some(ver.to_string());
            }
        }
    }
    None
}

/// Runs `adb version` and returns the parsed version string.
pub fn version(adb: &dyn Adb) -> Option<String> {
    adb.run(&["version"], None, SHORT)
        .ok()
        .filter(|o| o.ok)
        .and_then(|o| parse_version(&o.text()))
}

fn valid_ipv4(token: &str) -> Option<String> {
    let ip_str = token.split('/').next()?.trim();
    let ip: std::net::Ipv4Addr = ip_str.parse().ok()?;
    (!ip.is_loopback() && !ip.is_unspecified() && !ip.is_link_local()).then(|| ip.to_string())
}

/// Reads a device's WLAN IPv4 address from `ip -4 addr show wlan0` or `ip route`.
pub fn parse_ip(text: &str) -> Option<String> {
    for line in text.lines() {
        let tokens: Vec<&str> = line.split_whitespace().collect();
        for pair in tokens.windows(2) {
            if pair[0] == "inet" {
                if let Some(ip) = valid_ipv4(pair[1]) {
                    return Some(ip);
                }
            }
        }
    }
    let mut fallback: Option<String> = None;
    for line in text.lines() {
        let tokens: Vec<&str> = line.split_whitespace().collect();
        for pair in tokens.windows(2) {
            if pair[0] == "src" {
                if let Some(ip) = valid_ipv4(pair[1]) {
                    if line.contains("wlan") {
                        return Some(ip);
                    }
                    if fallback.is_none() {
                        fallback = Some(ip);
                    }
                }
            }
        }
    }
    fallback
}

/// How a device is reached.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Link {
    Usb,
    Network,
    Emulator,
}

/// What adb says of a device.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Reach {
    /// Ready for commands.
    Ready,
    /// The device has not allowed this computer yet: its screen asks.
    Unauthorized,
    /// Known to adb, but not answering.
    Offline,
    /// Linux: the USB device cannot be opened (udev rules).
    NoPermissions,
    /// Anything else adb says (recovery, sideload, bootloader, authorizing).
    Other,
}

/// One line of `adb devices -l`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Listed {
    pub serial: String,
    pub reach: Reach,
    /// adb's own word for the state, for `Other`.
    pub state: String,
    pub link: Link,
    /// `model:` with its underscores as spaces, where adb names one.
    pub model: Option<String>,
}

const KEYS: [&str; 5] = ["usb", "product", "model", "device", "transport_id"];

fn is_key(token: &str) -> bool {
    token
        .split_once(':')
        .is_some_and(|(k, v)| KEYS.contains(&k) && !v.is_empty())
}

/// The serial says how the device is reached: `host:port` and the mDNS names are the network.
pub fn link_of(serial: &str) -> Link {
    if serial.starts_with("emulator-") {
        Link::Emulator
    } else if serial.contains("._adb") || serial.contains(':') {
        Link::Network
    } else {
        Link::Usb
    }
}

/// Reads `adb devices -l`.
pub fn parse_devices(text: &str) -> Vec<Listed> {
    let mut out = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with("List of devices") || line.starts_with('*') {
            continue;
        }
        let mut tokens = line.split_whitespace();
        let Some(serial) = tokens.next() else {
            continue;
        };
        let rest: Vec<&str> = tokens.collect();
        let state_words: Vec<&str> = rest.iter().take_while(|t| !is_key(t)).copied().collect();
        let state = state_words.join(" ");
        let first = state_words.first().copied().unwrap_or("");
        let reach = match first {
            "device" => Reach::Ready,
            "unauthorized" => Reach::Unauthorized,
            "offline" => Reach::Offline,
            "no" if state_words.get(1) == Some(&"permissions") => Reach::NoPermissions,
            _ => Reach::Other,
        };
        let model = rest
            .iter()
            .filter_map(|t| t.strip_prefix("model:"))
            .next()
            .map(|m| m.replace('_', " "));
        out.push(Listed {
            serial: serial.to_string(),
            reach,
            state,
            link: link_of(serial),
            model,
        });
    }
    out
}

/// A device that wireless debugging offers on the network (`adb mdns services`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Found {
    pub name: String,
    /// `host:port`.
    pub address: String,
    /// True for the pairing service: it wants the code its screen shows; false for one adb can connect to.
    pub pairing: bool,
}

/// Reads `adb mdns services`.
pub fn parse_mdns(text: &str) -> Vec<Found> {
    text.lines()
        .filter_map(|l| {
            let t: Vec<&str> = l.split_whitespace().collect();
            if t.len() < 3 || !t[1].starts_with("_adb") {
                return None;
            }
            Some(Found {
                name: t[0].to_string(),
                address: t[2].to_string(),
                pairing: t[1].contains("pairing"),
            })
        })
        .collect()
}

/// A Peanuts Native build installed on a device.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Installed {
    pub package: String,
    /// "Peanuts Native test build" and the like.
    pub label: String,
    pub version: Option<String>,
    /// Its package says it is debuggable (`run-as` reaches its folders).
    pub debuggable: bool,
    /// The Peanuts Native test or developer build, debuggable: the only builds Mistel sends anything to. The release
    /// build and other builds on the device (a player's own) get nothing.
    pub usable: bool,
}

/// The Peanuts Native test build, made for tests like these.
pub const TEST_BUILD: &str = "dev.nxnative.android.test.peanuts";
/// The Peanuts Native developer build.
pub const DEV_BUILD: &str = "dev.nxnative.android.peanutsdev";
/// The Peanuts Native release build: Mistel sends it nothing.
pub const RELEASE_BUILD: &str = "dev.nxnative.android.peanuts";

/// Whether Mistel may send commands and files to this package.
pub fn allowed(package: &str) -> bool {
    package == TEST_BUILD || package == DEV_BUILD
}

/// What a ready device tells of itself.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct About {
    pub maker: Option<String>,
    pub model: Option<String>,
    pub android: Option<String>,
    /// The device's clock, seconds since 1970, to compare its file times with this computer's.
    pub now: Option<i64>,
    pub peanuts: Vec<Installed>,
}

/// The one shell line that asks a device about itself (read only: properties and the package manager's list).
pub const ABOUT: &str = "echo \"maker=$(getprop ro.product.manufacturer)\"; echo \"model=$(getprop ro.product.model)\"; \
echo \"android=$(getprop ro.build.version.release)\"; echo \"now=$(date +%s)\"; \
for p in $(pm list packages dev.nxnative.android | tr -d '\\r' | cut -d: -f2); do echo \"pkg=$p\"; \
dumpsys package \"$p\" | grep -E \"versionName=|pkgFlags=|flags=\"; done";

/// The name a Peanuts package goes by; None for a package that is no Peanuts Native build.
pub fn label(package: &str) -> Option<String> {
    let named = match package {
        "dev.nxnative.android.peanuts" => "Peanuts Native",
        "dev.nxnative.android.test.peanuts" => "Peanuts Native test build",
        "dev.nxnative.android.peanutsdev" => "Peanuts Native developer build",
        p if !p.contains("peanuts") => return None,
        // dev.nxnative.android.<kind>.peanuts: another build of the app, named by its kind
        p => match p
            .strip_prefix("dev.nxnative.android.")
            .and_then(|k| k.strip_suffix(".peanuts"))
        {
            Some(kind) if !kind.contains('.') => {
                return Some(format!("Peanuts Native {kind} build"))
            }
            _ => "Peanuts Native build",
        },
    };
    Some(named.to_string())
}

fn some(v: &str) -> Option<String> {
    let v = v.trim();
    (!v.is_empty()).then(|| v.to_string())
}

/// Reads the answer to [`ABOUT`].
pub fn parse_about(text: &str) -> About {
    let mut a = About::default();
    let mut current: Option<Installed> = None;
    for line in text.lines() {
        let line = line.trim();
        if let Some(p) = line.strip_prefix("pkg=") {
            a.peanuts.extend(current.take());
            current = label(p).map(|l| Installed {
                package: p.to_string(),
                label: l,
                version: None,
                debuggable: false,
                usable: false,
            });
        } else if let Some(v) = line.strip_prefix("versionName=") {
            if let Some(c) = current.as_mut() {
                if c.version.is_none() {
                    c.version = some(v);
                }
            }
        } else if let Some(f) = line
            .strip_prefix("pkgFlags=")
            .or_else(|| line.strip_prefix("flags="))
        {
            if let Some(c) = current.as_mut() {
                if f.split(|ch: char| !ch.is_ascii_alphanumeric() && ch != '_')
                    .any(|w| w == "DEBUGGABLE")
                {
                    c.debuggable = true;
                }
                c.usable = c.debuggable && allowed(&c.package);
            }
        } else if let Some(v) = line.strip_prefix("maker=") {
            a.maker = some(v);
        } else if let Some(v) = line.strip_prefix("model=") {
            a.model = some(v);
        } else if let Some(v) = line.strip_prefix("android=") {
            a.android = some(v);
        } else if let Some(v) = line.strip_prefix("now=") {
            a.now = v.trim().parse().ok();
        }
    }
    a.peanuts.extend(current);
    // The test build first: it is the one made for this.
    a.peanuts
        .sort_by_key(|p| (!p.usable, p.package != TEST_BUILD));
    a
}

/// A word for a shell line on the device, in single quotes.
pub fn quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    #[test]
    fn devices_in_every_state() {
        // Made up: serials, models and addresses.
        let text = "List of devices attached\n\
            THOR0000TEST01         device usb:1-4 product:thor model:AYN_Thor device:thor transport_id:3\n\
            thor.test:40100     offline transport_id:4\n\
            PHONE00002             unauthorized usb:1-2 transport_id:5\n\
            adb-THOR0000TEST01-AbCdEf._adb-tls-connect._tcp device product:thor model:AYN_Thor device:thor transport_id:6\n\
            emulator-5554          device product:sdk_gphone64 model:sdk_gphone64_x86_64 device:emu64x transport_id:7\n\
            0123456789ABCDEF       no permissions (missing udev rules? user is in the plugdev group); see [http://developer.android.com/tools/device.html] usb:1-1 transport_id:8\n\
            TABLET0003             recovery usb:1-3 product:tab model:Tab device:tab transport_id:9\n";
        let d = parse_devices(text);
        assert_eq!(d.len(), 7);
        assert_eq!(
            (d[0].reach, d[0].link, d[0].model.as_deref()),
            (Reach::Ready, Link::Usb, Some("AYN Thor"))
        );
        assert_eq!((d[1].reach, d[1].link), (Reach::Offline, Link::Network));
        assert_eq!(d[2].reach, Reach::Unauthorized);
        assert_eq!((d[3].reach, d[3].link), (Reach::Ready, Link::Network));
        assert_eq!(d[4].link, Link::Emulator);
        assert_eq!(d[5].reach, Reach::NoPermissions);
        assert!(d[5].state.starts_with("no permissions"));
        assert_eq!(
            (d[6].reach, d[6].state.as_str()),
            (Reach::Other, "recovery")
        );
    }

    #[test]
    fn no_devices_is_an_empty_list() {
        assert!(parse_devices("* daemon not running; starting now at tcp:5037\n* daemon started successfully\nList of devices attached\n\n").is_empty());
    }

    #[test]
    fn mdns_lists_connect_and_pairing() {
        let text = "List of discovered mdns services\n\
            adb-THOR0000TEST01-AbCdEf\t_adb-tls-connect._tcp\tthor.test:37155\n\
            adb-THOR0000TEST01-AbCdEf\t_adb-tls-pairing._tcp\tthor.test:41231\n";
        let f = parse_mdns(text);
        assert_eq!(f.len(), 2);
        assert_eq!(
            (f[0].address.as_str(), f[0].pairing),
            ("thor.test:37155", false)
        );
        assert!(f[1].pairing);
    }

    #[test]
    fn about_names_the_peanuts_builds() {
        // Made up: versions; the package names are the real ones.
        let text = "maker=AYN\r\nmodel=AYN Thor\r\nandroid=13\r\nnow=1765000000\r\n\
            pkg=dev.nxnative.android.peanuts\r\n    versionName=0.1.11\r\n    pkgFlags=[ HAS_CODE ALLOW_CLEAR_USER_DATA ]\r\n\
            pkg=dev.nxnative.android.test.peanuts\r\n    versionName=0.1.11-test\r\n    pkgFlags=[ HAS_CODE DEBUGGABLE ALLOW_CLEAR_USER_DATA ]\r\n\
            pkg=dev.nxnative.android\r\n    versionName=1.0\r\n    pkgFlags=[ DEBUGGABLE ]\r\n";
        let a = parse_about(
            &Out {
                ok: true,
                stdout: text.as_bytes().to_vec(),
                stderr: String::new(),
            }
            .text(),
        );
        assert_eq!(
            (a.model.as_deref(), a.android.as_deref(), a.now),
            (Some("AYN Thor"), Some("13"), Some(1765000000))
        );
        // upstream's own test app is no Peanuts build; the test build comes first
        assert_eq!(a.peanuts.len(), 2);
        assert_eq!(a.peanuts[0].package, "dev.nxnative.android.test.peanuts");
        assert!(a.peanuts[0].debuggable && a.peanuts[0].usable);
        assert_eq!(a.peanuts[1].label, "Peanuts Native");
        assert!(!a.peanuts[1].debuggable && !a.peanuts[1].usable);
        assert_eq!(a.peanuts[1].version.as_deref(), Some("0.1.11"));
        assert_eq!(
            label("dev.nxnative.android.manual.peanuts").as_deref(),
            Some("Peanuts Native manual build")
        );
        assert_eq!(label("dev.nxnative.android"), None);
    }

    #[test]
    fn find_looks_in_order_and_says_where() {
        let env: HashMap<&str, &str> = [
            ("ANDROID_HOME", "/sdk"),
            ("PATH", "/usr/bin"),
            ("HOME", "/tmp/player"),
        ]
        .into();
        let get = |k: &str| env.get(k).map(|v| v.to_string());
        let exe = if cfg!(windows) { "adb.exe" } else { "adb" };
        let sdk = Path::new("/sdk").join("platform-tools").join(exe);
        let found = find(None, None, &get, &|p: &Path| p == sdk);
        assert_eq!(found, Ok(sdk.clone()));
        let chosen = PathBuf::from("/opt/adb");
        assert_eq!(
            find(Some(chosen.as_path()), None, &get, &|_: &Path| true),
            Ok(chosen.clone())
        );
        let none = find(None, None, &get, &|_: &Path| false).unwrap_err();
        assert_eq!(none[0], sdk.display().to_string());
        assert!(none.iter().any(|p| p.contains("usr")));
    }

    #[test]
    fn find_supports_folders_quotes_and_managed_dir() {
        let env: HashMap<&str, &str> = [
            ("MISTEL_ADB", "/env/adb"),
            ("ANDROID_HOME", "/sdk"),
            ("LOCALAPPDATA", "/local"),
            ("USERPROFILE", "/profile"),
            ("HOME", "/tmp/player"),
        ]
        .into();
        let get = |k: &str| env.get(k).map(|v| v.to_string());
        let exe = if cfg!(windows) { "adb.exe" } else { "adb" };

        let folder_adb = Path::new("/custom/tools").join(exe);
        assert_eq!(
            find(
                Some(Path::new(" \"/custom/tools\" ")),
                None,
                &get,
                &|p: &Path| p == folder_adb
            ),
            Ok(folder_adb.clone())
        );

        let managed_dir = Path::new("/data/platform-tools");
        let managed_adb = managed_dir.join(exe);
        let sdk_adb = Path::new("/sdk").join("platform-tools").join(exe);
        assert_eq!(
            find(None, Some(managed_dir), &get, &|p: &Path| {
                p == managed_adb || p == sdk_adb
            }),
            Ok(managed_adb)
        );

        let no_env = |_: &str| None;
        let fallback_err = find(None, None, &no_env, &|_: &Path| false).unwrap_err();
        if cfg!(windows) {
            assert!(fallback_err
                .iter()
                .any(|p| p.contains("C:\\platform-tools")));
        } else {
            assert!(fallback_err.iter().any(|p| p.contains("/usr/local/bin")));
        }
    }

    #[test]
    fn about_handles_flags_and_duplicate_version_names() {
        let text = "maker=AYN\r\nmodel=AYN Thor\r\nandroid=15\r\nnow=1765000000\r\n\
            pkg=dev.nxnative.android.peanutsdev\r\n\
                versionName=0.2.0-dev\r\n\
                flags=[ SYSTEM HAS_CODE DEBUGGABLE ]\r\n\
                pkgFlags=[ HAS_CODE ALLOW_CLEAR_USER_DATA ]\r\n\
                versionName=0.0.0-hidden\r\n";
        let a = parse_about(text);
        assert_eq!(a.peanuts.len(), 1);
        assert_eq!(a.peanuts[0].version.as_deref(), Some("0.2.0-dev"));
        assert!(a.peanuts[0].debuggable);
        assert!(a.peanuts[0].usable);
        assert!(ABOUT.contains("tr -d '\\r'"));
        assert!(!ABOUT.contains("grep -m2"));
    }

    #[test]
    fn parses_adb_version_and_wlan_ip() {
        let v =
            "Android Debug Bridge version 1.0.41\nVersion 35.0.2-12147458\nInstalled as /sdk/adb\n";
        assert_eq!(parse_version(v).as_deref(), Some("35.0.2"));
        assert_eq!(
            parse_version("Android Debug Bridge version 1.0.41\n").as_deref(),
            Some("1.0.41")
        );
        assert_eq!(parse_version("not adb"), None);

        let ip_addr = "24: wlan0: <BROADCAST,MULTICAST,UP> mtu 1500\n    inet 198.51.100.42/24 brd 198.51.100.255 scope global wlan0\n";
        assert_eq!(parse_ip(ip_addr).as_deref(), Some("198.51.100.42"));

        let ip_route = "198.51.100.0/24 dev wlan0 proto kernel scope link src 198.51.100.42\n";
        assert_eq!(parse_ip(ip_route).as_deref(), Some("198.51.100.42"));

        let loopback_only = "1: lo: <LOOPBACK>\n    inet 127.0.0.1/8 scope host lo\n    inet 169.254.1.2/16 scope link\n";
        assert_eq!(parse_ip(loopback_only), None);
    }

    #[test]
    fn quote_keeps_any_name_one_word() {
        assert_eq!(quote("Max HP"), "'Max HP'");
        assert_eq!(quote("Link's \"bow\""), "'Link'\\''s \"bow\"'");
    }

    #[test]
    fn why_takes_adbs_last_word() {
        let o = Out {
            ok: false,
            stdout: Vec::new(),
            stderr: "adb: device 'X' not found\n".into(),
        };
        assert_eq!(o.why(), "adb: device 'X' not found");
        assert_eq!(Out::default().why(), "adb gave no reason");
    }

    #[test]
    fn pipe_collector_returns_output_when_pipe_stays_open() {
        struct StuckPipe {
            first: &'static [u8],
            sent: bool,
            release: std::sync::mpsc::Receiver<()>,
        }

        impl Read for StuckPipe {
            fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
                if !self.sent {
                    self.sent = true;
                    let n = self.first.len().min(buf.len());
                    buf[..n].copy_from_slice(&self.first[..n]);
                    return Ok(n);
                }
                let _ = self.release.recv();
                Ok(0)
            }
        }

        let (tx_out, rx_out) = std::sync::mpsc::channel();
        let (tx_err, rx_err) = std::sync::mpsc::channel();
        let out = PipeCollector::spawn(StuckPipe {
            first: b"List of devices attached\n",
            sent: false,
            release: rx_out,
        });
        let err = PipeCollector::spawn(StuckPipe {
            first: b"",
            sent: false,
            release: rx_err,
        });

        let start = Instant::now();
        let (stdout, stderr) = drain_pipes(out, err, Duration::from_millis(50));
        assert!(start.elapsed() < Duration::from_secs(1));
        assert_eq!(stdout, b"List of devices attached\n");
        assert!(stderr.is_empty());
        drop(tx_out);
        drop(tx_err);
    }
}
