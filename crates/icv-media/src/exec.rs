//! Running the external tools.
//!
//! Every tool runs as its own process from an argument vector (never
//! through a shell), with stdin closed, a deadline after which it is killed,
//! and bounded capture of what it writes: stdout up to a limit (more is an
//! error, since the callers parse it), the last part of stderr for error
//! messages. Both pipes are read on their own threads until the end, also
//! past the limits, so a chatty tool never blocks on a full pipe. On Linux
//! the peak resident memory of the process is sampled from `/proc` while it
//! runs.
//!
//! Limits on CPU and memory come from the tools' own options (thread
//! counts, set by the callers), an optional `nice` in front of the command,
//! and the container's limits: this crate forbids `unsafe`, so it cannot
//! set rlimits in the child.

use std::ffi::{OsStr, OsString};
use std::io::{BufRead, BufReader, Read};
use std::path::PathBuf;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use crate::error::{Error, Result};

/// How much of stderr is kept for error messages.
pub const STDERR_TAIL: usize = 4096;

/// One run of a tool.
#[derive(Debug, Clone)]
pub struct Invocation {
    /// Short name for messages (`vips`, `ffmpeg`).
    pub tool: String,
    pub program: OsString,
    pub args: Vec<OsString>,
    /// Added to the inherited environment.
    pub env: Vec<(OsString, OsString)>,
    pub timeout: Duration,
    /// More stdout than this fails the run with [`Error::BadOutput`].
    pub stdout_limit: usize,
    /// Run under `nice -n <increment>` (the path of `nice`).
    pub nice: Option<(PathBuf, i32)>,
}

/// A finished run.
#[derive(Debug, Clone)]
pub struct Finished {
    pub status: ExitStatus,
    pub stdout: Vec<u8>,
    /// The last [`STDERR_TAIL`] bytes of stderr.
    pub stderr_tail: Vec<u8>,
    pub elapsed: Duration,
    /// Peak resident set size of the process in bytes, sampled while it ran
    /// (Linux only; a peak in the last few milliseconds can be missed).
    pub peak_rss: Option<u64>,
}

impl Finished {
    /// The end of stderr as text, trimmed, for messages.
    pub fn stderr_text(&self) -> String {
        String::from_utf8_lossy(&self.stderr_tail)
            .trim()
            .to_string()
    }
}

impl Invocation {
    pub fn new(tool: impl Into<String>, program: impl Into<OsString>) -> Self {
        Self {
            tool: tool.into(),
            program: program.into(),
            args: Vec::new(),
            env: vec![("LC_ALL".into(), "C".into())],
            timeout: Duration::from_secs(60),
            stdout_limit: 1 << 20,
            nice: None,
        }
    }

    pub fn arg(mut self, arg: impl AsRef<OsStr>) -> Self {
        self.args.push(arg.as_ref().to_os_string());
        self
    }

    pub fn args<I, S>(mut self, args: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: AsRef<OsStr>,
    {
        self.args
            .extend(args.into_iter().map(|a| a.as_ref().to_os_string()));
        self
    }

    pub fn env(mut self, key: impl AsRef<OsStr>, value: impl AsRef<OsStr>) -> Self {
        self.env
            .push((key.as_ref().to_os_string(), value.as_ref().to_os_string()));
        self
    }

    pub fn timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    pub fn stdout_limit(mut self, bytes: usize) -> Self {
        self.stdout_limit = bytes;
        self
    }

    pub fn nice(mut self, nice: Option<(PathBuf, i32)>) -> Self {
        self.nice = nice;
        self
    }

    /// The full argument vector that is executed, program first.
    pub fn argv(&self) -> Vec<OsString> {
        let mut argv = Vec::with_capacity(self.args.len() + 4);
        if let Some((nice, n)) = &self.nice {
            argv.push(nice.clone().into_os_string());
            argv.push("-n".into());
            argv.push(n.to_string().into());
        }
        argv.push(self.program.clone());
        argv.extend(self.args.iter().cloned());
        argv
    }

    /// Runs the tool and returns however it ended. Fails only when it
    /// could not be started, ran out of time, or wrote too much to stdout.
    pub fn run(&self) -> Result<Finished> {
        self.run_inner(None)
    }

    /// Like [`run`](Self::run), and calls `on_line` with each line of
    /// stdout as it arrives (for progress reports). The lines are kept in
    /// [`Finished::stdout`] as well, up to the limit.
    pub fn run_with_lines(&self, on_line: &mut dyn FnMut(&str)) -> Result<Finished> {
        self.run_inner(Some(on_line))
    }

    /// Runs the tool and fails with [`Error::ToolFailed`] unless it exited
    /// with status 0.
    pub fn run_ok(&self) -> Result<Finished> {
        let done = self.run()?;
        self.check(done)
    }

    /// [`Error::ToolFailed`] unless `done` exited with status 0.
    pub fn check(&self, done: Finished) -> Result<Finished> {
        if done.status.success() {
            Ok(done)
        } else {
            Err(Error::ToolFailed {
                tool: self.tool.clone(),
                status: done.status.to_string(),
                detail: last_lines(&done.stderr_text(), 6),
            })
        }
    }

    fn run_inner(&self, mut on_line: Option<&mut dyn FnMut(&str)>) -> Result<Finished> {
        let argv = self.argv();
        let mut cmd = Command::new(&argv[0]);
        cmd.args(&argv[1..])
            .envs(self.env.iter().map(|(k, v)| (k, v)))
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let start = Instant::now();
        let child = cmd.spawn().map_err(|source| Error::Spawn {
            tool: self.tool.clone(),
            source,
        })?;
        let mut child = KillOnDrop(Some(child));
        let pid = child.get().id();

        let stdout = child.get().stdout.take();
        let stderr = child.get().stderr.take();
        let (line_tx, line_rx) = mpsc::channel::<String>();
        let want_lines = on_line.is_some();
        let limit = self.stdout_limit;
        let out_thread =
            thread::spawn(move || read_stdout(stdout, limit, want_lines.then_some(line_tx)));
        let err_thread = thread::spawn(move || read_stderr_tail(stderr));

        let deadline = start + self.timeout;
        let mut peak = None;
        let mut pause = Duration::from_millis(1);
        let status = loop {
            if let Some(cb) = on_line.as_deref_mut() {
                while let Ok(line) = line_rx.try_recv() {
                    cb(&line);
                }
            }
            peak = max_opt(peak, peak_rss(pid));
            match child.get().try_wait() {
                Ok(Some(status)) => break status,
                Ok(None) => {}
                Err(e) => {
                    return Err(Error::Spawn {
                        tool: self.tool.clone(),
                        source: e,
                    });
                }
            }
            if Instant::now() >= deadline {
                child.kill_and_wait();
                let _ = out_thread.join();
                let _ = err_thread.join();
                return Err(Error::Timeout {
                    tool: self.tool.clone(),
                    after: self.timeout,
                });
            }
            thread::sleep(pause);
            pause = (pause * 2).min(Duration::from_millis(20));
        };
        child.disarm();
        let elapsed = start.elapsed();
        let (stdout, overflow) = out_thread.join().unwrap_or_default();
        let stderr_tail = err_thread.join().unwrap_or_default();
        if let Some(cb) = on_line {
            while let Ok(line) = line_rx.try_recv() {
                cb(&line);
            }
        }
        if overflow {
            return Err(Error::BadOutput {
                tool: self.tool.clone(),
                detail: format!("more than {} bytes on stdout", self.stdout_limit),
            });
        }
        Ok(Finished {
            status,
            stdout,
            stderr_tail,
            elapsed,
            peak_rss: peak,
        })
    }
}

/// Kills the child if it is still owned when dropped (an early return or a
/// panic), so no tool outlives the call that started it.
struct KillOnDrop(Option<Child>);

impl KillOnDrop {
    fn get(&mut self) -> &mut Child {
        self.0.as_mut().expect("child present")
    }

    fn kill_and_wait(&mut self) {
        if let Some(mut c) = self.0.take() {
            let _ = c.kill();
            let _ = c.wait();
        }
    }

    fn disarm(&mut self) {
        self.0 = None;
    }
}

impl Drop for KillOnDrop {
    fn drop(&mut self) {
        self.kill_and_wait();
    }
}

fn read_stdout(
    pipe: Option<std::process::ChildStdout>,
    limit: usize,
    lines: Option<mpsc::Sender<String>>,
) -> (Vec<u8>, bool) {
    let Some(pipe) = pipe else {
        return (Vec::new(), false);
    };
    let mut kept = Vec::new();
    let mut overflow = false;
    let mut reader = BufReader::new(pipe);
    let mut line = Vec::new();
    loop {
        line.clear();
        // Lines are cut at 64 KiB so a tool without newlines cannot make
        // this buffer grow without bound.
        match (&mut reader).take(64 * 1024).read_until(b'\n', &mut line) {
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }
        if kept.len() + line.len() <= limit {
            kept.extend_from_slice(&line);
        } else {
            overflow = true;
        }
        if let Some(tx) = &lines {
            let text = String::from_utf8_lossy(&line);
            let _ = tx.send(text.trim_end_matches(['\n', '\r']).to_string());
        }
    }
    (kept, overflow)
}

fn read_stderr_tail(pipe: Option<std::process::ChildStderr>) -> Vec<u8> {
    let Some(mut pipe) = pipe else {
        return Vec::new();
    };
    let mut tail: Vec<u8> = Vec::with_capacity(STDERR_TAIL * 2);
    let mut buf = [0u8; 8192];
    loop {
        match pipe.read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                tail.extend_from_slice(&buf[..n]);
                if tail.len() > STDERR_TAIL * 2 {
                    tail.drain(..tail.len() - STDERR_TAIL);
                }
            }
        }
    }
    if tail.len() > STDERR_TAIL {
        tail.drain(..tail.len() - STDERR_TAIL);
    }
    tail
}

fn max_opt(a: Option<u64>, b: Option<u64>) -> Option<u64> {
    match (a, b) {
        (Some(x), Some(y)) => Some(x.max(y)),
        (x, None) => x,
        (None, y) => y,
    }
}

/// The process's peak resident set size (`VmHWM`), in bytes.
#[cfg(target_os = "linux")]
fn peak_rss(pid: u32) -> Option<u64> {
    let status = std::fs::read_to_string(format!("/proc/{pid}/status")).ok()?;
    parse_vm_hwm(&status)
}

#[cfg(not(target_os = "linux"))]
fn peak_rss(_pid: u32) -> Option<u64> {
    None
}

/// Reads `VmHWM:   123456 kB` from `/proc/<pid>/status`.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub(crate) fn parse_vm_hwm(status: &str) -> Option<u64> {
    let line = status.lines().find(|l| l.starts_with("VmHWM:"))?;
    let kb: u64 = line
        .trim_start_matches("VmHWM:")
        .split_whitespace()
        .next()?
        .parse()
        .ok()?;
    Some(kb * 1024)
}

/// The last `n` non-empty lines of `text`, joined with "; ".
pub(crate) fn last_lines(text: &str, n: usize) -> String {
    let lines: Vec<&str> = text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    let start = lines.len().saturating_sub(n);
    let joined = lines[start..].join("; ");
    if joined.is_empty() {
        "no message".to_string()
    } else {
        joined
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn argv_puts_nice_in_front() {
        let inv = Invocation::new("vips", "vips")
            .args(["copy", "a", "b"])
            .nice(Some(("/usr/bin/nice".into(), 10)));
        let argv: Vec<String> = inv
            .argv()
            .into_iter()
            .map(|a| a.into_string().unwrap())
            .collect();
        assert_eq!(
            argv,
            ["/usr/bin/nice", "-n", "10", "vips", "copy", "a", "b"]
        );
    }

    #[test]
    fn reads_vm_hwm() {
        let status = "Name:\tvips\nVmPeak:\t  999 kB\nVmHWM:\t   2048 kB\nVmRSS:\t 100 kB\n";
        assert_eq!(parse_vm_hwm(status), Some(2048 * 1024));
        assert_eq!(parse_vm_hwm("Name: x\n"), None);
    }

    #[test]
    fn keeps_last_lines() {
        assert_eq!(last_lines("a\n\nb\nc\n", 2), "b; c");
        assert_eq!(last_lines("", 2), "no message");
    }

    #[cfg(unix)]
    #[test]
    fn runs_and_captures() {
        let done = Invocation::new("sh", "/bin/sh")
            .args(["-c", "echo out; echo err >&2; exit 3"])
            .run()
            .unwrap();
        assert_eq!(done.status.code(), Some(3));
        assert_eq!(done.stdout, b"out\n");
        assert_eq!(done.stderr_text(), "err");
        let inv = Invocation::new("sh", "/bin/sh").args(["-c", "echo bad >&2; exit 1"]);
        let err = inv.run_ok().unwrap_err();
        assert!(err.to_string().contains("bad"), "{err}");
    }

    #[cfg(unix)]
    #[test]
    fn kills_on_timeout() {
        let start = Instant::now();
        let err = Invocation::new("sleep", "/bin/sleep")
            .arg("30")
            .timeout(Duration::from_millis(200))
            .run()
            .unwrap_err();
        assert!(matches!(err, Error::Timeout { .. }), "{err}");
        assert!(start.elapsed() < Duration::from_secs(5));
    }

    #[cfg(unix)]
    #[test]
    fn bounds_stdout_and_keeps_draining() {
        // 4 MiB on stdout and 1 MiB on stderr must neither block nor be
        // kept whole.
        let inv = Invocation::new("sh", "/bin/sh")
            .args([
                "-c",
                "head -c 1048576 /dev/zero >&2; head -c 4194304 /dev/zero | tr '\\0' 'x'",
            ])
            .stdout_limit(1024)
            .timeout(Duration::from_secs(30));
        let err = inv.run().unwrap_err();
        assert!(matches!(err, Error::BadOutput { .. }), "{err}");
        let done = Invocation::new("sh", "/bin/sh")
            .args(["-c", "head -c 1048576 /dev/zero | tr '\\0' 'e' >&2"])
            .run()
            .unwrap();
        assert_eq!(done.stderr_tail.len(), STDERR_TAIL);
    }

    #[cfg(unix)]
    #[test]
    fn delivers_lines_as_they_come() {
        let mut seen = Vec::new();
        let done = Invocation::new("sh", "/bin/sh")
            .args(["-c", "printf 'a=1\\nb=2\\n'; printf 'c=3'"])
            .run_with_lines(&mut |l| seen.push(l.to_string()))
            .unwrap();
        assert!(done.status.success());
        assert_eq!(seen, ["a=1", "b=2", "c=3"]);
    }

    #[test]
    fn missing_program_is_a_spawn_error() {
        let err = Invocation::new("nope", "/nonexistent/tool-xyz")
            .run()
            .unwrap_err();
        assert!(matches!(err, Error::Spawn { .. }), "{err}");
        assert!(!err.is_retryable());
    }
}
