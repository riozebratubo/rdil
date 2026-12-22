//! rdil-work on Windows (DIL's dil_work_win32.cpp): Task Scheduler 2.0 for tasks, BITS for
//! the system's downloads, through rdil-sys's taskschd.rs.
//!
//! A scheduled task is a task under \DIL\<app id>\ that starts the exe with
//!
//! ```text
//!     --dil-task <name> --dil-task-data <base64> --dil-task-tag <tag> [--dil-task-once]
//! ```
//!
//! and a BITS download that ends starts it with `--dil-download-done <job guid>`. Either
//! way the app makes no window: install() runs it and exits with what it answers.
//!
//! Tasks are registered per user, interactive token, least privilege, one per tag; a
//! one-shot deletes itself after it runs. BITS jobs are remembered in
//! <files>\dil_work\bits.tsv -- "id TAB guid TAB path TAB on-done task TAB final state" --
//! since a job that has been completed is gone from BITS and its id must still answer
//! download_status().

use crate::download::{DownloadState, DownloadStatus, SystemDownload};
use crate::{Request, Result};
use rdil_sys::taskschd::{BitsJob, ExecTask, Scheduler, bg, guid_parse, guid_text};

pub(crate) fn unavailable_reason() -> Option<&'static str> {
    None
}

fn app_id() -> String {
    rdil_host_windows::app_info().map_or_else(rdil_sys::identity::app_id, |i| i.id.to_string())
}

fn folder() -> String {
    format!("\\DIL\\{}", app_id())
}

/// The name tasks had before task_name() told tags apart: the tag with every character
/// Task Scheduler might not take made '_'.
fn plain_task_name(tag: &str) -> String {
    let out: String = tag.chars().map(|c| if c.is_alphanumeric() || matches!(c, '.' | '-' | '_' | ' ') { c } else { '_' }).collect();
    if out.is_empty() { "task".into() } else { out }
}

/// A task name Task Scheduler takes; a tag that had to be changed for that (or the empty
/// one) gets its own hash after '~', which no plain name holds.
pub fn task_name(tag: &str) -> String {
    let out = plain_task_name(tag);
    if !tag.is_empty() && out == tag {
        return out;
    }
    let h = tag.bytes().fold(2_166_136_261u32, |h, c| (h ^ u32::from(c)).wrapping_mul(16_777_619));
    format!("{out}~{h:08x}")
}

/// One command-line argument, quoted the way CommandLineToArgvW reads it back.
pub fn quoted_arg(s: &str) -> String {
    let mut out = String::from("\"");
    let mut bs = 0;
    for c in s.chars() {
        match c {
            '\\' => {
                bs += 1;
                out.push(c);
            }
            '"' => {
                out.push_str(&"\\".repeat(bs)); // doubled: they precede a quote now
                out.push_str("\\\"");
                bs = 0;
            }
            _ => {
                out.push(c);
                bs = 0;
            }
        }
    }
    out.push_str(&"\\".repeat(bs)); // likewise before the closing quote
    out.push('"');
    out
}

/// A task this app registered for `tag` under its plain name, before task names told tags
/// apart: deleted, but only when its own command line names the tag.
fn drop_plain_named(s: &Scheduler, tag: &str) {
    let plain = plain_task_name(tag);
    if plain == task_name(tag) {
        return;
    }
    let Some(have) = s.arguments(&folder(), &plain) else { return };
    let mark = format!("--dil-task-tag {}", quoted_arg(tag));
    if let Some(at) = have.find(&mark)
        && (at + mark.len() == have.len() || have.as_bytes()[at + mark.len()] == b' ')
    {
        s.delete(&folder(), &plain);
    }
}

fn now_unix_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
}

/// Local time as Task Scheduler writes it: "2026-09-30T14:05:00".
fn local_stamp(unix_s: i64) -> String {
    let t = rdil_sys::time::local_parts(unix_s);
    format!("{:04}-{:02}-{:02}T{:02}:{:02}:{:02}", t.year, t.month, t.day, t.hour, t.minute, t.second)
}

struct Exec {
    tag: String,
    args: String,
    description: String,
    start: String,
    period_ms: i64,
    charging: bool,
    network: bool,
    idle: bool,
    wake: bool,
    unlimited: bool,
    run_now: bool,
}

fn register_definition(e: &Exec) -> bool {
    let Some(s) = Scheduler::connect() else {
        rdil_core::log::error("dil.work", "Task Scheduler is not available");
        return false;
    };
    drop_plain_named(&s, &e.tag);
    let t = ExecTask {
        folder: folder(),
        name: task_name(&e.tag),
        exe: rdil_sys::win::exe_path(),
        args: e.args.clone(),
        description: e.description.clone(),
        start: e.start.clone(),
        period_minutes: if e.period_ms > 0 { (e.period_ms / 60_000).max(1) } else { 0 },
        charging: e.charging,
        network: e.network,
        idle: e.idle,
        wake: e.wake,
        unlimited: e.unlimited,
        run_now: e.run_now,
    };
    match s.register(&t) {
        Ok(()) => true,
        Err(hr) => {
            rdil_core::log::error("dil.work", &format!("Task Scheduler refused '{}' (0x{:08x})", e.tag, hr as u32));
            false
        }
    }
}

fn register_task(r: &Request, tag: &str) -> bool {
    let mut args = format!("--dil-task {} --dil-task-data \"{}\" --dil-task-tag {}", quoted_arg(&r.task), rdil_ui::builtins::base64_encode(&r.data), quoted_arg(tag));
    if r.period_ms <= 0 {
        args += " --dil-task-once";
    }
    let e = Exec {
        tag: tag.into(),
        args,
        description: format!("dil::work task '{}' of {}", r.task, app_id()),
        start: local_stamp((now_unix_ms() + r.delay_ms.max(0) + 999) / 1000),
        period_ms: r.period_ms,
        charging: r.charging,
        network: r.network || r.unmetered,
        idle: r.idle,
        wake: false,
        unlimited: false,
        run_now: r.delay_ms <= 2000,
    };
    if !register_definition(&e) {
        return false;
    }
    rdil_core::log::info("dil.work", &format!("scheduled '{}' as '{tag}'", r.task));
    true
}

fn delete_task(tag: &str) {
    if let Some(s) = Scheduler::connect() {
        s.delete(&folder(), &task_name(tag));
        drop_plain_named(&s, tag);
    }
}

fn task_exists(tag: &str) -> bool {
    Scheduler::connect().is_some_and(|s| s.exists(&folder(), &task_name(tag)))
}

pub(crate) fn schedule(r: &Request, tag: &str) -> bool {
    register_task(r, tag)
}

pub(crate) fn cancel(tag: &str) {
    delete_task(tag);
    delete_task(&format!("{tag} retry"));
}

pub(crate) fn scheduled(tag: &str) -> bool {
    task_exists(tag) || task_exists(&format!("{tag} retry"))
}

// ---- BITS, and what is remembered of its jobs ----

#[derive(Clone, Debug, Default, PartialEq)]
struct Record {
    id: i64,
    guid: String,
    path: String,
    on_done: String,
    /// 0 still BITS's; else a DownloadState
    final_state: i32,
}

fn bits_file() -> String {
    format!("{}\\bits.tsv", crate::state_dir())
}

/// bits.tsv is read, changed and written whole by the app and by the process BITS starts
/// when a job ends: a named mutex, one per state file, holds across both.
struct BitsLock(#[allow(dead_code)] Option<rdil_sys::win::NamedMutex>);

impl BitsLock {
    fn new() -> BitsLock {
        let h = bits_file().bytes().fold(2_166_136_261u32, |h, c| (h ^ u32::from(c)).wrapping_mul(16_777_619));
        BitsLock(rdil_sys::win::NamedMutex::hold(&format!("Local\\dil.work.bits.{h:08x}"), 10_000))
    }
}

fn read_records() -> Vec<Record> {
    let text = std::fs::read_to_string(bits_file()).unwrap_or_default();
    text.lines()
        .filter_map(|l| {
            let p: Vec<&str> = l.split('\t').collect();
            (p.len() >= 5).then(|| Record { id: p[0].parse().unwrap_or(0), guid: p[1].into(), path: p[2].into(), on_done: p[3].into(), final_state: p[4].parse().unwrap_or(0) })
        })
        .collect()
}

fn write_records(rs: &[Record]) {
    let text: String = rs.iter().map(|r| format!("{}\t{}\t{}\t{}\t{}\n", r.id, r.guid, r.path, r.on_done, r.final_state)).collect();
    let tmp = format!("{}.tmp", bits_file());
    if std::fs::write(&tmp, text).is_ok() {
        let _ = std::fs::rename(&tmp, bits_file());
    }
}

/// What BITS says of a job, settling it when it has ended: a transferred job is completed
/// (the file moves into place), a failed one cancelled.
fn settle(r: &mut Record) -> (DownloadStatus, bool) {
    let mut s = DownloadStatus { id: r.id, path: r.path.clone(), ..DownloadStatus::default() };
    if r.final_state != 0 {
        s.state = if r.final_state == DownloadState::Done as i32 { DownloadState::Done } else { DownloadState::Failed };
        return (s, false);
    }
    let Some(job) = guid_parse(&r.guid).and_then(|g| BitsJob::open(&g)) else {
        s.state = DownloadState::Failed;
        s.error = "the BITS job is gone".into();
        r.final_state = DownloadState::Failed as i32;
        return (s, true);
    };
    let st = job.status();
    s.received = st.transferred as i64;
    s.total = if st.total == u64::MAX { -1 } else { st.total as i64 };
    let mut changed = false;
    s.state = match st.state {
        bg::QUEUED | bg::CONNECTING => DownloadState::Queued,
        bg::TRANSFERRING => DownloadState::Running,
        bg::SUSPENDED | bg::TRANSIENT_ERROR => DownloadState::Paused,
        bg::TRANSFERRED | bg::ACKNOWLEDGED => {
            if st.state == bg::TRANSFERRED {
                job.complete();
            }
            r.final_state = DownloadState::Done as i32;
            changed = true;
            DownloadState::Done
        }
        _ => {
            s.error = job.error_text();
            job.cancel();
            r.final_state = DownloadState::Failed as i32;
            changed = true;
            DownloadState::Failed
        }
    };
    (s, changed)
}

pub(crate) fn system_download(d: &SystemDownload) -> i64 {
    let mut path = d.path.clone();
    if path.len() < 2 || (path.as_bytes()[1] != b':' && !path.starts_with('\\')) {
        path = format!("{}\\{path}", crate::files_dir());
    }
    let path = path.replace('/', "\\");
    if let Some(slash) = path.rfind('\\') {
        let _ = std::fs::create_dir_all(&path[..slash]);
    }
    let name = format!("{}: {}", app_id(), if d.title.is_empty() { &d.url } else { &d.title });
    let Some((job, g)) = BitsJob::create(&name, &d.url, &path) else {
        rdil_core::log::error("dil.work", &format!("system_download: BITS is not available or refused {}", d.url));
        return 0;
    };
    if !d.headers.is_empty() {
        job.set_headers(&d.headers.iter().map(|(k, v)| format!("{k}: {v}\r\n")).collect::<String>());
    }
    if d.unmetered_only {
        job.unmetered_only();
    }
    let gs = guid_text(&g);
    let exe = rdil_sys::win::exe_path();
    job.notify_with(&exe, &format!("\"{exe}\" --dil-download-done {gs}"));
    // the record goes down before the job starts, both under the lock: a small file can be
    // through before this is written, and the process BITS then starts finds no record
    let _hold = BitsLock::new();
    let mut rs = read_records();
    let id = rs.iter().map(|r| r.id).max().unwrap_or(0) + 1;
    rs.push(Record { id, guid: gs.clone(), path, on_done: d.on_done_task.clone(), final_state: 0 });
    write_records(&rs);
    if !job.resume() {
        rdil_core::log::error("dil.work", &format!("system_download: BITS would not start {}", d.url));
        job.cancel();
        rs.pop();
        write_records(&rs);
        return 0;
    }
    rdil_core::log::info("dil.work", &format!("BITS job {gs} is download #{id}"));
    id
}

pub(crate) fn system_status(id: i64) -> DownloadStatus {
    let _hold = BitsLock::new();
    let mut rs = read_records();
    for i in 0..rs.len() {
        if rs[i].id == id {
            let (s, changed) = settle(&mut rs[i]);
            if changed {
                write_records(&rs);
            }
            return s;
        }
    }
    DownloadStatus { id, ..DownloadStatus::default() }
}

pub(crate) fn system_cancel(id: i64) {
    let _hold = BitsLock::new();
    let mut rs = read_records();
    for r in rs.iter_mut().filter(|r| r.id == id && r.final_state == 0) {
        if let Some(job) = guid_parse(&r.guid).and_then(|g| BitsJob::open(&g)) {
            job.cancel();
        }
        r.final_state = DownloadState::Failed as i32;
    }
    write_records(&rs);
}

// ---- for rdil-alarm ----

/// A Task Scheduler task of the app's folder that starts the exe with `args` at
/// `at_unix_ms` (one already due starts at once), waking the machine when `wake` says
/// so, with no time limit; the same tag replaces.
pub fn register_exec(tag: &str, args: &str, at_unix_ms: i64, wake: bool, description: &str) -> bool {
    let e = Exec { tag: tag.into(), args: args.into(), description: description.into(), start: local_stamp(at_unix_ms / 1000), period_ms: 0, charging: false, network: false, idle: false, wake, unlimited: true, run_now: at_unix_ms <= now_unix_ms() + 2000 };
    if !register_definition(&e) {
        return false;
    }
    rdil_core::log::info("dil.work", &format!("scheduled '{tag}' at {at_unix_ms}"));
    true
}

pub fn delete_exec(tag: &str) {
    delete_task(tag);
}

pub fn exec_exists(tag: &str) -> bool {
    task_exists(tag)
}

// ---- the launches ----

/// Runs the task in this process: the exit code (0 success, 1 retry -- a one-shot retry
/// scheduled five minutes out -- 2 failure).
pub fn run_task_command(name: &str, data_base64: &str, tag: &str, once: bool) -> i32 {
    let data = rdil_ui::builtins::base64_decode(data_base64);
    let r = crate::run(name, &data, None);
    if once && !tag.is_empty() {
        // a one-shot that ran is not scheduled any more; its retry task too
        delete_task(tag);
    }
    if r == Result::Retry {
        let base = if tag.is_empty() { name } else { tag };
        let base = base.strip_suffix(" retry").unwrap_or(base);
        register_task(&Request { task: name.into(), data, delay_ms: 5 * 60 * 1000, network: true, ..Request::default() }, &format!("{base} retry"));
        return 1;
    }
    if r == Result::Failure { 2 } else { 0 }
}

/// Settles a finished BITS job (the file moved into place) and runs its on-done task.
pub fn download_done_command(guid: &str) -> i32 {
    let (done, ok, found) = {
        let _hold = BitsLock::new();
        let mut rs = read_records();
        let mut out = (Record::default(), false, false);
        for i in 0..rs.len() {
            if rs[i].guid.eq_ignore_ascii_case(guid) {
                let (s, changed) = settle(&mut rs[i]);
                if changed {
                    write_records(&rs);
                }
                out = (rs[i].clone(), s.state == DownloadState::Done, matches!(s.state, DownloadState::Done | DownloadState::Failed));
                break;
            }
        }
        out
    };
    if found && !done.on_done.is_empty() {
        crate::run(&done.on_done, &format!("{}\n{}\n{}", done.id, if ok { "done" } else { "failed" }, done.path), None);
    }
    if found { 0 } else { 2 }
}

fn arg(args: &[String], name: &str) -> Option<String> {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned()
}

/// The same, for a program with no app around it (examples/work_probe.rs).
#[doc(hidden)]
pub fn run_launch_for_test() {
    run_launch();
}

/// A launch by Task Scheduler or by BITS: what it was started for, and out.
pub(crate) fn run_launch() {
    let args: Vec<String> = std::env::args().collect();
    if let Some(task) = arg(&args, "--dil-task") {
        let code = run_task_command(&task, &arg(&args, "--dil-task-data").unwrap_or_default(), &arg(&args, "--dil-task-tag").unwrap_or_default(), args.iter().any(|a| a == "--dil-task-once"));
        std::process::exit(code);
    }
    if let Some(guid) = arg(&args, "--dil-download-done") {
        std::process::exit(download_done_command(&guid));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_and_arguments() {
        assert_eq!(task_name("sync"), "sync");
        assert!(task_name("a/b").starts_with("a_b~"));
        assert_ne!(task_name("a/b"), task_name("a:b"));
        assert!(task_name("").starts_with("task~"));
        assert_eq!(quoted_arg("plain"), "\"plain\"");
        assert_eq!(quoted_arg("a\"b"), "\"a\\\"b\"");
        assert_eq!(quoted_arg("C:\\dir\\"), "\"C:\\dir\\\\\"");
        assert_eq!(quoted_arg("x\\\"y"), "\"x\\\\\\\"y\"");
    }
}
