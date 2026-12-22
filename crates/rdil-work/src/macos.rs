//! rdil-work on the Mac (DIL's dil_work_macos.mm): a LaunchAgent per request, through
//! rdil-sys's launchd.rs, that starts the program with
//!
//! ```text
//!     --dil-task <name> --dil-task-data <base64> --dil-task-tag <tag> [--dil-task-once] [--dil-task-net] [--dil-task-ac]
//! ```
//!
//! as Task Scheduler does on Windows and a systemd user timer on Linux: install() runs it,
//! with no window, and exits with what it answers. launchd has no condition on the mains or
//! the network: both are looked at when it runs, and an unmet one is a Retry. `idle` is
//! not kept. There is no system downloader; download() runs one in the app.

use crate::{Request, Result};
use rdil_sys::macos::launchd::{self, Start};

pub(crate) fn unavailable_reason() -> Option<&'static str> {
    (!launchd::available()).then_some("no launchctl to start the app later")
}

fn app_id() -> String {
    let id = rdil_sys::identity::app_id();
    if id.is_empty() { "app".into() } else { id }
}

fn now_unix_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
}

fn register_task(r: &Request, tag: &str) -> bool {
    let mut argv = vec![launchd::program(), "--dil-task".into(), r.task.clone(), "--dil-task-data".into(), rdil_ui::builtins::base64_encode(&r.data), "--dil-task-tag".into(), tag.into()];
    if r.period_ms <= 0 {
        argv.push("--dil-task-once".into());
    }
    if r.network || r.unmetered {
        argv.push("--dil-task-net".into());
    }
    if r.charging {
        argv.push("--dil-task-ac".into());
    }
    let s = Start { tag: tag.into(), argv, at_unix_ms: now_unix_ms() + r.delay_ms.max(0), period_ms: r.period_ms.max(0), persisted: r.persisted, interactive: false };
    match launchd::set(&app_id(), &s) {
        Ok(()) => true,
        Err(e) => {
            rdil_core::log::error("dil.work", &format!("schedule '{tag}': {e}"));
            false
        }
    }
}

pub(crate) fn schedule(r: &Request, tag: &str) -> bool {
    register_task(r, tag)
}

pub(crate) fn cancel(tag: &str) {
    launchd::remove(&app_id(), tag);
    launchd::remove(&app_id(), &format!("{tag} retry"));
}

pub(crate) fn scheduled(tag: &str) -> bool {
    launchd::exists(&app_id(), tag) || launchd::exists(&app_id(), &format!("{tag} retry"))
}

// ---- for rdil-alarm (Windows' register_exec) ----

/// The program started with `args` at `at_unix_ms` (one already due starts at once); the
/// same tag replaces. Kept across a logout; `interactive` for an alarm's ring.
pub fn register_exec(tag: &str, args: &[String], at_unix_ms: i64, interactive: bool) -> bool {
    let s = Start { tag: tag.into(), argv: std::iter::once(launchd::program()).chain(args.iter().cloned()).collect(), at_unix_ms, period_ms: 0, persisted: true, interactive };
    match launchd::set(&app_id(), &s) {
        Ok(()) => true,
        Err(e) => {
            rdil_core::log::error("dil.work", &format!("register '{tag}': {e}"));
            false
        }
    }
}

pub fn delete_exec(tag: &str) {
    launchd::remove(&app_id(), tag);
}

pub fn exec_exists(tag: &str) -> bool {
    launchd::exists(&app_id(), tag)
}

// ---- the launch ----

/// Runs the task in this process: the exit code (0 success, 1 retry -- a one-shot retry
/// five minutes out -- 2 failure).
pub fn run_task_command(name: &str, data_base64: &str, tag: &str, once: bool, net: bool, ac: bool) -> i32 {
    let data = rdil_ui::builtins::base64_decode(data_base64);
    let r = if net && rdil_sys::macos::network::now().is_some_and(|p| !p.online) {
        rdil_core::log::info("dil.work", &format!("task '{name}': no network; later"));
        Result::Retry
    } else if ac && !launchd::on_mains() {
        rdil_core::log::info("dil.work", &format!("task '{name}': on battery; later"));
        Result::Retry
    } else {
        crate::run(name, &data, None)
    };
    if once && !tag.is_empty() {
        // a one-shot that ran is not scheduled any more (its calendar would match again
        // next year)
        launchd::remove(&app_id(), tag);
    }
    if r == Result::Retry {
        let base = if tag.is_empty() { name } else { tag };
        let base = base.strip_suffix(" retry").unwrap_or(base);
        register_task(&Request { task: name.into(), data, delay_ms: 5 * 60 * 1000, network: net, charging: ac, ..Request::default() }, &format!("{base} retry"));
        return 1;
    }
    if r == Result::Failure { 2 } else { 0 }
}

fn arg(args: &[String], name: &str) -> Option<String> {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned()
}

/// A launch by an agent: what it was started for, and out.
pub(crate) fn run_launch() {
    let args: Vec<String> = std::env::args().collect();
    if let Some(task) = arg(&args, "--dil-task") {
        launchd::leave_job();
        let has = |f: &str| args.iter().any(|a| a == f);
        let code = run_task_command(&task, &arg(&args, "--dil-task-data").unwrap_or_default(), &arg(&args, "--dil-task-tag").unwrap_or_default(), has("--dil-task-once"), has("--dil-task-net"), has("--dil-task-ac"));
        std::process::exit(code);
    }
}
