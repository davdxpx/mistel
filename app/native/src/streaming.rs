//! Streaming subprocess runner for `mistel_core::recomp::RecompRunner` with live log forwarding
//! and cooperative cancellation.

use std::io::{BufRead, BufReader};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::Arc;
use std::time::Duration;

use mistel_core::error::io_error;
use mistel_core::recomp::{CmdOutput, RecompRunner};
use mistel_core::{Error, Result};

use crate::components::Fit;

/// Executes external tools while streaming stdout/stderr lines into an `mpsc::Sender` and
/// polling an atomic cancellation flag.
pub struct StreamingRecompRunner {
    tx: Sender<(Fit, String, String)>,
    source: String,
    cancel: Arc<AtomicBool>,
}

impl StreamingRecompRunner {
    pub fn new(
        tx: Sender<(Fit, String, String)>,
        source: impl Into<String>,
        cancel: Arc<AtomicBool>,
    ) -> Self {
        Self {
            tx,
            source: source.into(),
            cancel,
        }
    }
}

impl RecompRunner for StreamingRecompRunner {
    fn run(
        &self,
        program: &Path,
        args: &[String],
        cwd: Option<&Path>,
        env: &[(&str, &str)],
    ) -> Result<CmdOutput> {
        let mut cmd = Command::new(program);
        cmd.args(args);
        if let Some(dir) = cwd {
            cmd.current_dir(dir);
        }
        cmd.env("PYTHONUTF8", "1");
        cmd.env("PYTHONIOENCODING", "utf-8");
        cmd.env("PYTHONUNBUFFERED", "1");
        for &(k, v) in env {
            cmd.env(k, v);
        }
        cmd.stdout(Stdio::piped());
        cmd.stderr(Stdio::piped());

        let mut child = cmd.spawn().map_err(|e| io_error(program, &e))?;
        let stdout_pipe = child.stdout.take();
        let stderr_pipe = child.stderr.take();

        let tx_out = self.tx.clone();
        let src_out = self.source.clone();
        let out_handle = std::thread::spawn(move || {
            let mut acc = String::new();
            if let Some(pipe) = stdout_pipe {
                let reader = BufReader::new(pipe);
                for line in reader.lines() {
                    match line {
                        Ok(line) => {
                            acc.push_str(&line);
                            acc.push('\n');
                            let _ = tx_out.send((Fit::Ok, src_out.clone(), line));
                        }
                        Err(_) => break,
                    }
                }
            }
            acc
        });

        let tx_err = self.tx.clone();
        let src_err = self.source.clone();
        let err_handle = std::thread::spawn(move || {
            let mut acc = String::new();
            if let Some(pipe) = stderr_pipe {
                let reader = BufReader::new(pipe);
                for line in reader.lines() {
                    match line {
                        Ok(line) => {
                            acc.push_str(&line);
                            acc.push('\n');
                            let _ = tx_err.send((Fit::Warn, src_err.clone(), line));
                        }
                        Err(_) => break,
                    }
                }
            }
            acc
        });

        let status = loop {
            if self.cancel.load(Ordering::Relaxed) {
                let _ = child.kill();
                let _ = child.wait();
                let _ = out_handle.join();
                let _ = err_handle.join();
                let _ = self.tx.send((
                    Fit::Warn,
                    self.source.clone(),
                    "Cancelled by user.".to_string(),
                ));
                return Err(Error::Value("Operation cancelled by user.".to_string()));
            }
            match child.try_wait() {
                Ok(Some(st)) => break st,
                Ok(None) => std::thread::sleep(Duration::from_millis(40)),
                Err(e) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    let _ = out_handle.join();
                    let _ = err_handle.join();
                    return Err(io_error(program, &e));
                }
            }
        };

        let stdout = out_handle.join().unwrap_or_default();
        let stderr = err_handle.join().unwrap_or_default();

        Ok(CmdOutput {
            status: status.code().unwrap_or(1),
            stdout,
            stderr,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    #[test]
    fn streaming_runner_captures_stdout_lines_and_exit_status() {
        let (tx, rx) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let runner = StreamingRecompRunner::new(tx, "test-proc", cancel);

        #[cfg(windows)]
        let (program, args) = (
            Path::new("cmd"),
            vec!["/C".to_string(), "echo hello".to_string()],
        );
        #[cfg(not(windows))]
        let (program, args) = (Path::new("echo"), vec!["hello".to_string()]);

        let out = runner
            .run(program, &args, None, &[])
            .expect("command should execute");
        assert_eq!(out.status, 0);
        assert!(out.stdout.contains("hello"), "stdout was: {:?}", out.stdout);

        let lines: Vec<(Fit, String, String)> = rx.try_iter().collect();
        assert!(
            lines.iter().any(|(fit, src, line)| *fit == Fit::Ok
                && src == "test-proc"
                && line.contains("hello")),
            "expected streamed stdout line on rx, got: {lines:?}"
        );
    }
}
