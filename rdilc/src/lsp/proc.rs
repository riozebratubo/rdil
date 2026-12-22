//! Running `rdilc --check` (dilc's run_process): no window, no stdin, stdout and stderr
//! through one pipe in the order written, killed past a deadline or once `cancel` is set.

use std::io::Read;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

pub struct Ran {
    pub output: String,
    /// the exit code; -1 when there is none (a signal, a kill)
    pub code: i32,
    pub timed_out: bool,
}

/// None when the program could not be started. A deadline of 0 waits however long.
pub fn run_process(args: &[String], deadline_ms: u64, cancel: Option<&AtomicBool>) -> Option<Ran> {
    let (first, rest) = args.split_first()?;
    let (mut reader, writer) = std::io::pipe().ok()?;
    let writer2 = writer.try_clone().ok()?;
    let mut cmd = Command::new(first);
    cmd.args(rest).stdin(Stdio::null()).stdout(Stdio::from(writer)).stderr(Stdio::from(writer2));
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let mut child = cmd.spawn().ok()?;
    // the pipe's write ends live in the child (and in `cmd`, dropped here)
    drop(cmd);
    // drained on its own thread: a child that hangs without writing blocks the read, and
    // the deadline has to run beside it
    let pump = std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = reader.read_to_end(&mut buf);
        buf
    });
    let started = Instant::now();
    let mut killed = false;
    let status = loop {
        match child.try_wait() {
            Ok(Some(st)) => break Some(st),
            Ok(None) => {}
            Err(_) => break None,
        }
        let over = deadline_ms > 0 && started.elapsed() >= Duration::from_millis(deadline_ms);
        if over || cancel.is_some_and(|c| c.load(Ordering::Relaxed)) {
            let _ = child.kill();
            let st = child.wait().ok();
            killed = true;
            break st;
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    let out = pump.join().unwrap_or_default();
    let code = if killed { -1 } else { status.and_then(|s| s.code()).unwrap_or(-1) };
    Some(Ran { output: String::from_utf8_lossy(&out).into_owned(), code, timed_out: killed })
}

/// A positive millisecond count from the environment, or `fallback`.
pub fn env_ms(name: &str, fallback: u64) -> u64 {
    std::env::var(name).ok().and_then(|v| v.trim().parse::<u64>().ok()).filter(|&v| v > 0).unwrap_or(fallback)
}
