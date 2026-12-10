//! Bounded subprocess execution with simultaneous dual-pipe draining and timeouts.

use std::io::{self, Read};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

use crate::fs::sanitize_terminal_text;

const MAX_PIPE_BYTES: usize = 8 * 1024 * 1024;

/// Result of running an external command within strict time and memory bounds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandOutput {
    /// Exit status code (`None` when killed by timeout or signal).
    pub exit_code: Option<i32>,
    /// True if execution exceeded the configured timeout.
    pub timed_out: bool,
    /// Bounded UTF-8 stdout capture.
    pub stdout: String,
    /// Bounded UTF-8 stderr capture.
    pub stderr: String,
    /// Execution time in milliseconds.
    pub duration_ms: u64,
}

/// Executes `program` with `args` in `cwd`, draining pipes up to `8 MiB` and enforcing `timeout_ms`.
///
/// # Errors
/// Returns a clear diagnostic string when spawning or waiting fails.
pub fn run_command_bounded(
    program: &str,
    args: &[&str],
    cwd: &Path,
    timeout_ms: u64,
) -> Result<CommandOutput, String> {
    run_command_bounded_env(program, args, &[], cwd, timeout_ms)
}

/// Executes `program` with `args` and extra `envs` in `cwd`, draining pipes up to `8 MiB` and enforcing `timeout_ms`.
///
/// # Errors
/// Returns a clear diagnostic string when spawning or waiting fails.
pub fn run_command_bounded_env(
    program: &str,
    args: &[&str],
    envs: &[(&str, &str)],
    cwd: &Path,
    timeout_ms: u64,
) -> Result<CommandOutput, String> {
    let start = Instant::now();
    let mut cmd = Command::new(program);
    cmd.args(args)
        .current_dir(cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    for &(k, v) in envs {
        cmd.env(k, v);
    }
    let mut child = cmd.spawn().map_err(|err| {
        format!(
            "Could not start '{program}': {err}. Check that '{program}' is installed and available on PATH."
        )
    })?;

    let stdout_pipe = child.stdout.take();
    let stderr_pipe = child.stderr.take();
    let stdout_buf = Arc::new(Mutex::new(Vec::new()));
    let stderr_buf = Arc::new(Mutex::new(Vec::new()));
    let (stdout_tx, stdout_rx) = mpsc::sync_channel(1);
    let (stderr_tx, stderr_rx) = mpsc::sync_channel(1);

    let stdout_shared = Arc::clone(&stdout_buf);
    let stdout_handle = std::thread::spawn(move || {
        read_pipe_bounded(stdout_pipe, &stdout_shared);
        if stdout_tx.send(()).is_err() {
            // Receiver already timed out; partial buffer snapshot was taken.
        }
    });
    let stderr_shared = Arc::clone(&stderr_buf);
    let stderr_handle = std::thread::spawn(move || {
        read_pipe_bounded(stderr_pipe, &stderr_shared);
        if stderr_tx.send(()).is_err() {
            // Receiver already timed out; partial buffer snapshot was taken.
        }
    });

    let deadline = Duration::from_millis(timeout_ms);
    let mut timed_out = false;
    let status = loop {
        match child.try_wait() {
            Ok(Some(st)) => break Some(st),
            Ok(None) => {
                if start.elapsed() >= deadline {
                    timed_out = true;
                    let _ = child.kill();
                    let _ = child.wait();
                    break None;
                }
                std::thread::sleep(Duration::from_millis(15));
            }
            Err(err) => {
                let _ = child.kill();
                return Err(format!("Failed while waiting for '{program}': {err}."));
            }
        }
    };

    if timed_out {
        let _ = stdout_rx.recv_timeout(Duration::from_millis(500));
        let _ = stderr_rx.recv_timeout(Duration::from_millis(500));
    } else {
        let _ = stdout_rx.recv();
        let _ = stderr_rx.recv();
        let _ = stdout_handle.join();
        let _ = stderr_handle.join();
    }

    let stdout = snapshot_pipe_bytes(&stdout_buf);
    let stderr = snapshot_pipe_bytes(&stderr_buf);
    let duration_ms = u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX);
    Ok(CommandOutput {
        exit_code: status.and_then(|s| s.code()),
        timed_out,
        stdout,
        stderr,
        duration_ms,
    })
}

fn read_pipe_bounded<R: Read>(pipe: Option<R>, out: &Arc<Mutex<Vec<u8>>>) {
    let Some(mut reader) = pipe else {
        return;
    };
    let mut chunk = [0u8; 64 * 1024];
    let mut skip_lock = false;
    loop {
        match reader.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => {
                if skip_lock {
                    continue;
                }
                if let Ok(mut buf) = out.lock() {
                    if buf.len() < MAX_PIPE_BYTES {
                        let room = MAX_PIPE_BYTES - buf.len();
                        buf.extend_from_slice(&chunk[..n.min(room)]);
                    }
                } else {
                    skip_lock = true;
                }
            }
            Err(err) if err.kind() == io::ErrorKind::Interrupted => {}
            Err(_) => break,
        }
    }
}

fn snapshot_pipe_bytes(out: &Arc<Mutex<Vec<u8>>>) -> String {
    match out.lock() {
        Ok(guard) => String::from_utf8_lossy(&guard).into_owned(),
        Err(_) => String::new(),
    }
}

/// Checks whether an external binary is discoverable on `PATH` using `--version` or `which`.
#[must_use]
pub fn probe_tool(program: &str, version_arg: &str, cwd: &Path) -> Option<String> {
    let output = run_command_bounded(program, &[version_arg], cwd, 4_000).ok()?;
    if output.exit_code != Some(0) || output.timed_out {
        return None;
    }
    let first_line = output
        .stdout
        .lines()
        .chain(output.stderr.lines())
        .find(|line| !line.trim().is_empty())?
        .trim()
        .to_string();
    Some(sanitize_terminal_text(&first_line))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn command_drains_over_8mib_without_sigpipe_and_captures_partial_on_timeout() {
        let big = run_command_bounded(
            "sh",
            &["-c", "yes a | head -c 9437184"],
            Path::new("."),
            10_000,
        )
        .unwrap();
        assert_eq!(big.exit_code, Some(0));
        assert!(!big.timed_out);
        assert_eq!(big.stdout.len(), 8 * 1024 * 1024);

        let partial =
            run_command_bounded("sh", &["-c", "echo partial; sleep 5"], Path::new("."), 300)
                .unwrap();
        assert!(partial.timed_out);
        assert!(
            partial.stdout.contains("partial"),
            "expected partial stdout, got: {:?}",
            partial.stdout
        );
        assert!(partial.duration_ms < 2500);
    }
}
