//! rdil-work on Linux (DIL's dil_work_linux.cpp): a systemd user timer per request, through
//! rdil-dbus's systemd.rs, that starts the program with
//!
//! ```text
//!     --dil-task <name> --dil-task-data <base64> --dil-task-tag <tag> [--dil-task-once] [--dil-task-net]
//! ```
//!
//! as Task Scheduler does on Windows: install() runs it, with no window, and exits with
//! what it answers. A request for the mains only is the service's ConditionACPower; one for
//! a network is looked at when it runs (systemd has no such condition): with none it is a
//! Retry. `idle` is not kept: Linux's user manager has no idle trigger. There is no system
//! downloader; download() runs one in the app.

use crate::{Request, Result};
use rdil_dbus::systemd::{self, Start};

pub(crate) fn unavailable_reason() -> Option<&'static str> {
    static THERE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    (!*THERE.get_or_init(systemd::available)).then_some("no systemd user manager to start the app later (systemctl --user)")
}

fn app_id() -> String {
    let id = rdil_sys::identity::app_id();
    if id.is_empty() { "app".into() } else { id }
}

/// The program to start (rdil-dbus's systemd::program).
pub fn program() -> String {
    systemd::program()
}

fn now_unix_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
}

fn register_task(r: &Request, tag: &str) -> bool {
    let mut argv = vec![program(), "--dil-task".into(), r.task.clone(), "--dil-task-data".into(), rdil_ui::builtins::base64_encode(&r.data), "--dil-task-tag".into(), tag.into()];
    if r.period_ms <= 0 {
        argv.push("--dil-task-once".into());
    }
    if r.network || r.unmetered {
        argv.push("--dil-task-net".into());
    }
    let s = Start { tag: tag.into(), argv, at_unix_ms: now_unix_ms() + r.delay_ms.max(0), period_ms: r.period_ms.max(0), on_mains: r.charging, persisted: r.persisted, description: format!("dil::work {} ({})", r.task, app_id()) };
    match systemd::set(&app_id(), &s) {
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
    systemd::remove(&app_id(), tag);
    systemd::remove(&app_id(), &format!("{tag} retry"));
}

pub(crate) fn scheduled(tag: &str) -> bool {
    systemd::exists(&app_id(), tag) || systemd::exists(&app_id(), &format!("{tag} retry"))
}

// ---- for rdil-alarm and rdil-notify (Windows' register_exec) ----

/// The program started with `args` at `at_unix_ms` (one already due starts at once); the
/// same tag replaces. Kept across a reboot.
pub fn register_exec(tag: &str, args: &[String], at_unix_ms: i64, description: &str) -> bool {
    let s = Start { tag: tag.into(), argv: std::iter::once(program()).chain(args.iter().cloned()).collect(), at_unix_ms, period_ms: 0, on_mains: false, persisted: true, description: description.into() };
    match systemd::set(&app_id(), &s) {
        Ok(()) => true,
        Err(e) => {
            rdil_core::log::error("dil.work", &format!("register '{tag}': {e}"));
            false
        }
    }
}

pub fn delete_exec(tag: &str) {
    systemd::remove(&app_id(), tag);
}

pub fn exec_exists(tag: &str) -> bool {
    systemd::exists(&app_id(), tag)
}

// ---- the launch ----

/// Whether the machine has a way out: a default route, IPv4's or IPv6's.
fn networked() -> bool {
    let v4 = std::fs::read_to_string("/proc/net/route").is_ok_and(|t| t.lines().skip(1).any(|l| l.split_whitespace().nth(1) == Some("00000000")));
    let v6 = std::fs::read_to_string("/proc/net/ipv6_route").is_ok_and(|t| t.lines().any(|l| l.starts_with("00000000000000000000000000000000 00") && !l.trim_end().ends_with(" lo")));
    v4 || v6
}

/// Runs the task in this process: the exit code (0 success, 1 retry -- a one-shot retry
/// five minutes out -- 2 failure).
pub fn run_task_command(name: &str, data_base64: &str, tag: &str, once: bool, net: bool) -> i32 {
    let data = rdil_ui::builtins::base64_decode(data_base64);
    let r = if net && !networked() {
        rdil_core::log::info("dil.work", &format!("task '{name}': no network; later"));
        Result::Retry
    } else {
        crate::run(name, &data, None)
    };
    if once && !tag.is_empty() {
        // a one-shot that ran is not scheduled any more
        systemd::remove(&app_id(), tag);
    }
    if r == Result::Retry {
        let base = if tag.is_empty() { name } else { tag };
        let base = base.strip_suffix(" retry").unwrap_or(base);
        register_task(&Request { task: name.into(), data, delay_ms: 5 * 60 * 1000, network: net, ..Request::default() }, &format!("{base} retry"));
        return 1;
    }
    if r == Result::Failure { 2 } else { 0 }
}

fn arg(args: &[String], name: &str) -> Option<String> {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned()
}

/// A launch by a timer: what it was started for, and out.
pub(crate) fn run_launch() {
    let args: Vec<String> = std::env::args().collect();
    if let Some(task) = arg(&args, "--dil-task") {
        let has = |f: &str| args.iter().any(|a| a == f);
        let code = run_task_command(&task, &arg(&args, "--dil-task-data").unwrap_or_default(), &arg(&args, "--dil-task-tag").unwrap_or_default(), has("--dil-task-once"), has("--dil-task-net"));
        std::process::exit(code);
    }
}
