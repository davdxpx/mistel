//! The live log: what Peanuts' host writes about cheats, read from `adb logcat`.
//!
//! The game's process writes its log into a file and copies each line to logcat with the tag `nxnative`
//! (`android/app/src/main/cpp/nxlaunch.c`); the cheat engine's lines start `[dm] cheats:` or `[dm] cheat "<name>"`,
//! with `[RED]` where something is refused (`dm/host/hle_cheats.c`). The control door logs its answers with the tag
//! `peanuts-ctl`. A `stats` line of the live control (`ctl: stats ... 59.8 fps`) carries the frame rate.

use std::io::{BufRead, BufReader};
use std::process::{Child, Stdio};
use std::sync::{Arc, Mutex};

use serde::Serialize;

use super::adb::Program;

/// How a line reads on the screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Kind {
    /// Facts: the file loaded, a command answered.
    Info,
    /// Something was written or put back.
    Ok,
    /// Refused, turned off, not found.
    Warn,
    Plain,
}

/// One line for the screen.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Line {
    /// `HH:MM:SS` on the device's clock.
    pub time: String,
    pub text: String,
    pub kind: Kind,
    /// The cheat the line is about, by its name in the device's file.
    pub cheat: Option<String>,
    /// The line turns that cheat off (refused at run time).
    pub off: bool,
    /// The frame rate a `stats` line gives; such a line is not shown.
    pub fps: Option<f64>,
    pub show: bool,
}

/// Splits a `logcat -v time` line: (time, tag, message).
pub fn split(line: &str) -> Option<(&str, &str, &str)> {
    // 12-06 14:02:11.123 I/nxnative( 4242): message
    let time = line.get(6..14)?;
    if !time.as_bytes().iter().enumerate().all(|(i, b)| {
        if i % 3 == 2 {
            *b == b':'
        } else {
            b.is_ascii_digit()
        }
    }) {
        return None;
    }
    let rest = line.get(19..)?;
    let slash = rest.find('/')?;
    let open = rest[slash..].find('(')? + slash;
    let close = rest[open..].find("): ")? + open;
    Some((time, rest[slash + 1..open].trim(), &rest[close + 3..]))
}

/// The name in `cheat "<name>"` or `cheats: "<name>"`, else in `no cheat "<name>"`.
fn cheat_name(msg: &str) -> Option<String> {
    for lead in ["cheat \"", "cheats: \""] {
        if let Some(i) = msg.find(lead) {
            let s = &msg[i + lead.len()..];
            return s.find('"').map(|e| s[..e].to_string());
        }
    }
    None
}

fn fps_of(msg: &str) -> Option<f64> {
    let i = msg.find(" fps")?;
    let head = &msg[..i];
    let start = head
        .rfind(|c: char| !(c.is_ascii_digit() || c == '.'))
        .map_or(0, |p| p + 1);
    head[start..].parse().ok()
}

/// What a logcat line means for the screen; None for a line that is not about cheats or the control door.
pub fn classify(raw: &str) -> Option<Line> {
    let (time, tag, msg) = split(raw)?;
    let line = |text: &str, kind| Line {
        time: time.to_string(),
        text: text.to_string(),
        kind,
        cheat: None,
        off: false,
        fps: None,
        show: true,
    };
    match tag {
        "peanuts-ctl" => Some(line(msg.trim(), Kind::Info)),
        "nxnative" => {
            let m = msg.trim().strip_prefix("[dm] ").unwrap_or(msg.trim());
            if m.contains("ctl: stats") {
                let fps = fps_of(m)?;
                return Some(Line {
                    fps: Some(fps),
                    show: false,
                    ..line(m, Kind::Info)
                });
            }
            let red = m.starts_with("[RED] ");
            let body = m.strip_prefix("[RED] ").unwrap_or(m);
            if !(body.starts_with("cheats:") || body.starts_with("cheat \"")) {
                return None;
            }
            let kind = if red {
                Kind::Warn
            } else if body.contains(": write ")
                || body.contains("written")
                || body.contains("alias of main mapped")
            {
                Kind::Ok
            } else if body.contains(": build ") {
                Kind::Info
            } else {
                Kind::Plain
            };
            let off = red
                && (body.contains("turning it off")
                    || body.contains("stays off")
                    || body.contains("skipped"));
            Some(Line {
                cheat: cheat_name(body),
                off,
                ..line(m, kind)
            })
        }
        _ => None,
    }
}

/// Hands every line of a log for the screen to `each`, until the log ends; then calls `ended`. A line is read as bytes
/// and made text with the bytes that are no UTF-8 replaced, so one odd byte does not end the log.
pub fn pump(mut r: impl BufRead, each: impl Fn(Line), ended: impl FnOnce()) {
    let mut buf = Vec::new();
    loop {
        buf.clear();
        match r.read_until(b'\n', &mut buf) {
            Ok(0) | Err(_) => break,
            Ok(_) => {
                let text = String::from_utf8_lossy(&buf);
                if let Some(line) = classify(text.trim_end()) {
                    each(line);
                }
            }
        }
    }
    ended();
}

/// The running `adb logcat` of the screen, if any.
#[derive(Default)]
pub struct Stream(Arc<Mutex<Option<Child>>>);

impl Stream {
    /// Follows the device's log, starting with its last `back` lines, and hands every line for the screen to `each`
    /// until [`Stream::stop`] or the device goes away; then `ended` runs, and an adb that ended on its own is reaped. A
    /// stream that was running stops first.
    pub fn start(
        &self,
        adb: &Program,
        serial: &str,
        back: u32,
        each: impl Fn(Line) + Send + 'static,
        ended: impl FnOnce() + Send + 'static,
    ) -> Result<(), String> {
        self.stop();
        let back = back.to_string();
        let mut child = adb
            .command(&[
                "-s",
                serial,
                "logcat",
                "-v",
                "time",
                "-T",
                &back,
                "-s",
                "nxnative:I",
                "peanuts-ctl:I",
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("adb logcat could not start: {e}"))?;
        let out = child.stdout.take().expect("piped");
        let pid = child.id();
        *self.0.lock().unwrap() = Some(child);
        let slot = self.0.clone();
        std::thread::spawn(move || {
            pump(BufReader::new(out), each, || {
                // this stream's adb, if it is still the one in the slot (a new start may have taken its place)
                let mut held = slot.lock().unwrap();
                if held.as_ref().is_some_and(|c| c.id() == pid) {
                    if let Some(mut c) = held.take() {
                        let _ = c.kill();
                        let _ = c.wait();
                    }
                }
                drop(held);
                ended();
            });
        });
        Ok(())
    }

    pub fn stop(&self) {
        if let Some(mut c) = self.0.lock().unwrap().take() {
            let _ = c.kill();
            let _ = c.wait();
        }
    }
}

impl Drop for Stream {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Made up: paths, names, numbers; the wording is the host's.
    #[test]
    fn the_host_lines_become_screen_lines() {
        let load = classify("12-06 14:02:11.123 I/nxnative( 4242): [dm] cheats: /data/user/0/p/files/cheats/0100000000ABC000/1122334455667788.txt: build 1122334455667788: 6 cheats (1 master, 2 on, 0 broken, 6 runnable)").unwrap();
        assert_eq!(
            (load.time.as_str(), load.kind, load.show),
            ("14:02:11", Kind::Info, true)
        );
        assert!(load.text.starts_with("cheats: "));

        let off = classify("12-06 14:02:12.001 W/nxnative( 4242): [dm] [RED] cheat \"Moon jump on L\": code at main+0x9C2D0 is not what it was made for, turning it off").unwrap();
        assert_eq!(
            (off.kind, off.off, off.cheat.as_deref()),
            (Kind::Warn, true, Some("Moon jump on L"))
        );

        let back = classify("12-06 14:02:20.500 I/nxnative( 4242): [dm] cheats: \"Run speed\" stopped running: 1 code word goes back to the game's own").unwrap();
        assert_eq!(
            (back.kind, back.off, back.cheat.as_deref()),
            (Kind::Plain, false, Some("Run speed"))
        );

        let write = classify("12-06 14:02:21.000 I/nxnative( 4242): [dm] cheat \"Coins never run out\": write 4 bytes of 0x270f at guest address 0x8001a2b3c0 (main+0x1A2B3C0)").unwrap();
        assert_eq!(write.kind, Kind::Ok);

        let missing = classify("12-06 14:02:22.000 W/nxnative( 4242): [dm] [RED] cheats: no cheat \"Old name\" in /x.txt to turn on").unwrap();
        assert_eq!(
            (missing.cheat.as_deref(), missing.off),
            (Some("Old name"), false)
        );
    }

    #[test]
    fn stats_give_the_frame_rate_unseen() {
        let s = classify("12-06 14:03:00.000 I/nxnative( 4242): [vk] ctl: stats at frame 3600, last 60 frames: 59.8 fps (59.8 presented), 16.72 ms a frame; per frame 812 draws").unwrap();
        assert_eq!((s.fps, s.show), (Some(59.8), false));
    }

    #[test]
    fn other_lines_are_left_out() {
        assert!(classify(
            "12-06 14:02:11.123 I/nxnative( 4242): [vk] swapchain 1080x2420, 3 images"
        )
        .is_none());
        assert!(classify("12-06 14:02:11.123 I/ActivityManager( 900): Start proc").is_none());
        assert!(classify("--------- beginning of main").is_none());
        let ctl = classify("12-06 14:02:10.000 I/peanuts-ctl(  999): play m3 ok").unwrap();
        assert_eq!((ctl.kind, ctl.text.as_str()), (Kind::Info, "play m3 ok"));
    }
}
