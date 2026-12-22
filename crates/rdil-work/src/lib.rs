//! rdil-work: work that outlives the app's process -- tasks the system runs later, and
//! downloads (DIL's dil/work; the app's BACKGROUND_WORK and
//! DOWNLOADS, the facade's `background_work` / `downloads` features).
//!
//! A task is a Rust function the app registers under a name before anything runs (DIL's
//! DIL_TASK, in rdil a call in the app's start-up), and schedules by name, from Rust or a
//! .dil handler (Work.schedule):
//!
//! ```ignore
//! rdil_work::register_task("sync", |cx, t| {
//!     let done = t.finisher();
//!     rdil_net::send(cx, rdil_net::Request::new(Method::Get, url), move |_cx, r| done.finish(if r.ok() { Result::Success } else { Result::Retry }));
//!     Result::Pending
//! });
//! rdil_work::schedule(&Request { task: "sync".into(), period_ms: 3_600_000, network: true, ..Default::default() });
//! ```
//!
//! The system runs it when it falls due and its conditions hold -- with the app open, in
//! the background, or with its process long gone (a new one is started with no screen in
//! it). A task touches no screen: it is given a context of its own (the runner's), with the
//! app's files directory, which rdil-net answers through; to hand something to a screen
//! that may be up, a poster.
//!
//! - Windows: a Task Scheduler task per request, under \DIL\<app id>\, starting the exe as
//!   `--dil-task <name>`: no window, the task, and out (win32.rs); BITS for the system's
//!   downloads.
//! - Android: JobScheduler, and a JobService that loads libmain.so and runs the task on a
//!   thread of its own (android.rs; DilWork.java in classes.dex); DownloadManager.
//! - Linux: a systemd user timer per request that starts the program as `--dil-task <name>`,
//!   as on Windows (linux.rs); no system downloader (download() runs one in the app).
//! - elsewhere: schedule() and the downloads answer false/0 and say why; run() still runs
//!   a task in-process, which is how a test calls one.

use rdil_ui::Cx;
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::{Arc, Condvar, Mutex};

mod download;
pub use download::{Download, DownloadState, DownloadStatus, SystemDownload, cancel_download, download, download_status, set_download_hook, system_download};

#[cfg(target_os = "android")]
pub mod android;
#[cfg(windows)]
pub mod win32;
#[cfg(all(target_os = "linux", not(target_os = "android")))]
pub mod linux;
#[cfg(target_os = "macos")]
pub mod macos;

/// What a task answers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Result {
    Success,
    /// not now: the system tries again later, backing off
    Retry,
    /// do not try again (a periodic one still comes round next period)
    Failure,
    /// still going: the task calls finish() when it is done
    Pending,
}

/// A task's function: the runner's context and the task.
pub type TaskFn = fn(&mut Cx, &mut Task) -> Result;

// ---- the registry ----

const MAX_TASKS: usize = 64;

static TASKS: Mutex<Vec<(String, TaskFn)>> = Mutex::new(Vec::new());

/// Registers a task under `name`, before anything runs (the app's start-up). At most 64
/// names; the last registration of a name wins.
pub fn register_task(name: &str, f: TaskFn) -> bool {
    let mut t = TASKS.lock().unwrap_or_else(|p| p.into_inner());
    if let Some(e) = t.iter_mut().find(|e| e.0 == name) {
        e.1 = f;
        return true;
    }
    if t.len() >= MAX_TASKS || name.is_empty() {
        return false;
    }
    t.push((name.to_string(), f));
    true
}

fn find(name: &str) -> Option<TaskFn> {
    download::register_builtin();
    TASKS.lock().unwrap_or_else(|p| p.into_inner()).iter().find(|e| e.0 == name).map(|e| e.1)
}

// ---- Task ----

struct Inner {
    finished: AtomicBool,
    /// -1 until finish(); then a Result
    result: AtomicI32,
    stop_seen: AtomicBool,
}

/// Finishes a Pending task from wherever its work ends (any thread).
#[derive(Clone)]
pub struct Finisher(Arc<Inner>);

impl Finisher {
    /// Only the first call counts.
    pub fn finish(&self, r: Result) {
        let r = if r == Result::Pending { Result::Success } else { r };
        // the result settles first and `finished` is raised after it, so the runner never
        // catches the default in between
        if self.0.result.compare_exchange(-1, r as i32, Ordering::Release, Ordering::Relaxed).is_err() {
            return;
        }
        self.0.finished.store(true, Ordering::Release);
        runner_wake();
    }
}

/// What a task runs when it is asked to stop.
type OnStop = Box<dyn FnMut(&mut Cx)>;

pub struct Task {
    name: String,
    data: String,
    inner: Arc<Inner>,
    stop: Option<Arc<AtomicBool>>,
    on_stop: Option<OnStop>,
}

impl Task {
    fn new(name: &str, data: &str, stop: Option<Arc<AtomicBool>>) -> Task {
        Task { name: name.into(), data: data.into(), inner: Arc::new(Inner { finished: AtomicBool::new(false), result: AtomicI32::new(-1), stop_seen: AtomicBool::new(false) }), stop, on_stop: None }
    }
    pub fn name(&self) -> &str {
        &self.name
    }
    pub fn data(&self) -> &str {
        &self.data
    }
    /// The system wants it to end: finish soon (Retry, to be run again).
    pub fn stopped(&self) -> bool {
        self.inner.stop_seen.load(Ordering::Acquire) || self.stop.as_ref().is_some_and(|s| s.load(Ordering::Acquire))
    }
    /// Runs on the runner's thread when stopped() becomes true: the place to cancel a
    /// request in flight.
    pub fn on_stop(&mut self, f: impl FnMut(&mut Cx) + 'static) {
        self.on_stop = Some(Box::new(f));
    }
    /// What a Pending task finishes with.
    pub fn finisher(&self) -> Finisher {
        Finisher(self.inner.clone())
    }
    pub fn finish(&self, r: Result) {
        self.finisher().finish(r);
    }
}

// ---- the runner ----

static RUN_LOCK: Mutex<bool> = Mutex::new(false);
static RUN_CV: Condvar = Condvar::new();

fn runner_wake() {
    *RUN_LOCK.lock().unwrap_or_else(|p| p.into_inner()) = true;
    RUN_CV.notify_all();
}

static FILES_DIR: Mutex<String> = Mutex::new(String::new());

/// Where the app keeps its files: what a task's context is given (the host's, at install).
pub fn files_dir() -> String {
    FILES_DIR.lock().unwrap_or_else(|p| p.into_inner()).clone()
}

/// The app's files directory for tasks: a host's own process sets it at install; a
/// headless one (a job's, an alarm's) from what the system handed it.
pub fn set_files_dir(dir: &str) {
    *FILES_DIR.lock().unwrap_or_else(|p| p.into_inner()) = dir.to_string();
}

/// A context for a task: the app's files directory, its posted work waking the runner.
fn task_context() -> Cx {
    let mut cx = Cx::new();
    rdil_core::PostHost::posted(&mut cx).set_wake(runner_wake);
    let dir = files_dir();
    if !dir.is_empty() {
        rdil_ui::screen::platform::set_files_dir(&mut cx, &dir);
    }
    cx
}

/// Runs a registered task now, on this thread, with a context of its own: pumping what
/// is posted to it while it is Pending (so rdil-net answers it), and watching `stop` for
/// the system wanting it to end. Failure for a name nobody registered.
pub fn run(name: &str, data: &str, stop: Option<Arc<AtomicBool>>) -> Result {
    let Some(f) = find(name) else {
        rdil_core::log::error("dil.work", &format!("no task named '{name}' in this build (register_task)"));
        return Result::Failure;
    };
    let mut cx = task_context();
    let mut t = Task::new(name, data, stop.clone());
    rdil_core::log::info("dil.work", &format!("task '{name}' starts"));
    let r = f(&mut cx, &mut t);
    if r != Result::Pending {
        rdil_core::log::info("dil.work", &format!("task '{name}' done ({r:?})"));
        return r;
    }
    let mut give_up: Option<std::time::Instant> = None;
    while !t.inner.finished.load(Ordering::Acquire) {
        rdil_core::post::run_posted(&mut cx);
        if stop.as_ref().is_some_and(|s| s.load(Ordering::Acquire)) && !t.inner.stop_seen.swap(true, Ordering::AcqRel) {
            rdil_core::log::info("dil.work", &format!("task '{name}' asked to stop"));
            if let Some(mut f) = t.on_stop.take() {
                f(&mut cx);
            }
            give_up = Some(std::time::Instant::now() + std::time::Duration::from_secs(5));
        }
        if give_up.is_some_and(|g| std::time::Instant::now() > g) {
            rdil_core::log::error("dil.work", &format!("task '{name}' did not finish after being stopped; left running"));
            std::mem::forget(cx); // what it left in flight may still name it
            return Result::Retry;
        }
        let woken = RUN_LOCK.lock().unwrap_or_else(|p| p.into_inner());
        let (mut woken, _) = RUN_CV.wait_timeout_while(woken, std::time::Duration::from_millis(20), |w| !*w).unwrap_or_else(|p| p.into_inner());
        *woken = false;
    }
    let r = match t.inner.result.load(Ordering::Acquire) {
        0 => Result::Success,
        1 => Result::Retry,
        _ => Result::Failure,
    };
    rdil_core::log::info("dil.work", &format!("task '{name}' done ({r:?})"));
    r
}

// ---- scheduling ----

#[derive(Clone, Debug, PartialEq)]
pub struct Request {
    /// a registered name
    pub task: String,
    /// handed to it as Task::data(); a few KB at most
    pub data: String,
    /// its identity: another under the same tag replaces it (empty: the task's name)
    pub tag: String,
    /// not before this much from now
    pub delay_ms: i64,
    /// again every this long; Android's floor is 15 minutes
    pub period_ms: i64,
    pub network: bool,
    /// ...that is not metered (implies network)
    pub unmetered: bool,
    pub charging: bool,
    /// only while the device is idle (Android; Windows: the user is away)
    pub idle: bool,
    /// survives a reboot
    pub persisted: bool,
    /// Android: run when any of these content:// URIs changes (once; the task schedules
    /// itself again to keep watching). Elsewhere ignored.
    pub content_uris: Vec<String>,
    pub content_descendants: bool,
    pub content_delay_ms: i64,
    pub content_max_delay_ms: i64,
}

impl Default for Request {
    fn default() -> Request {
        Request { task: String::new(), data: String::new(), tag: String::new(), delay_ms: 0, period_ms: 0, network: false, unmetered: false, charging: false, idle: false, persisted: true, content_uris: Vec::new(), content_descendants: true, content_delay_ms: 0, content_max_delay_ms: 0 }
    }
}

/// What a platform supplies (DIL's dil_work_backend.h).
pub(crate) mod backend {
    use super::*;
    #[cfg(target_os = "android")]
    use crate::android as os;
    #[cfg(all(target_os = "linux", not(target_os = "android")))]
    use crate::linux as os;
    #[cfg(target_os = "macos")]
    use crate::macos as os;
    #[cfg(windows)]
    use crate::win32 as os;

    /// Why scheduling cannot happen here; None when it can.
    pub fn unavailable_reason() -> Option<&'static str> {
        #[cfg(any(windows, target_os = "linux", target_os = "android", target_os = "macos"))]
        return os::unavailable_reason();
        #[cfg(not(any(windows, target_os = "linux", target_os = "android", target_os = "macos")))]
        Some("no scheduler of DIL's on this platform")
    }

    pub fn schedule(r: &Request, tag: &str) -> bool {
        #[cfg(any(windows, target_os = "linux", target_os = "android", target_os = "macos"))]
        return os::schedule(r, tag);
        #[cfg(not(any(windows, target_os = "linux", target_os = "android", target_os = "macos")))]
        {
            let _ = (r, tag);
            false
        }
    }

    pub fn cancel(tag: &str) {
        #[cfg(any(windows, target_os = "linux", target_os = "android", target_os = "macos"))]
        os::cancel(tag);
        let _ = tag;
    }

    pub fn scheduled(tag: &str) -> bool {
        #[cfg(any(windows, target_os = "linux", target_os = "android", target_os = "macos"))]
        return os::scheduled(tag);
        #[cfg(not(any(windows, target_os = "linux", target_os = "android", target_os = "macos")))]
        {
            let _ = tag;
            false
        }
    }
}

/// False when the platform has no scheduler for the app or refused it; the log says which.
pub fn schedule(r: &Request) -> bool {
    if r.task.is_empty() {
        rdil_core::log::error("dil.work", "schedule: no task named");
        return false;
    }
    if find(&r.task).is_none() {
        rdil_core::log::error("dil.work", &format!("schedule: no task named '{}' in this build (register_task)", r.task));
        return false;
    }
    if let Some(why) = backend::unavailable_reason() {
        rdil_core::log::error("dil.work", &format!("schedule '{}': {why}", r.task));
        return false;
    }
    backend::schedule(r, if r.tag.is_empty() { &r.task } else { &r.tag })
}

/// Takes a scheduled one out, by tag (or task name).
pub fn cancel(tag: &str) {
    backend::cancel(tag);
}

pub fn scheduled(tag: &str) -> bool {
    backend::scheduled(tag)
}

/// <files>/dil_work, made on first ask.
pub(crate) fn state_dir() -> String {
    let files = files_dir();
    if files.is_empty() {
        return files;
    }
    let dir = std::path::Path::new(&files).join("dil_work");
    let _ = std::fs::create_dir_all(&dir);
    dir.to_string_lossy().into_owned()
}

/// What a test of the downloads reaches (not for apps).
#[doc(hidden)]
pub mod testing {
    pub use crate::download::APP_BASE;

    pub fn set_files_dir(dir: &str) {
        crate::set_files_dir(dir);
    }

    /// A download() job's task data, as download() writes it.
    pub fn job_data(id: i64, url: &str, path: &str) -> String {
        crate::download::job_data(id, url, path)
    }
}

// ---- what Work.* reach ----

struct WorkBackend;

impl rdil_ui::screen::work::Backend for WorkBackend {
    fn schedule(&mut self, task: &str, data: &str, delay_ms: i64, period_ms: i64) -> bool {
        schedule(&Request { task: task.into(), data: data.into(), delay_ms, period_ms, ..Request::default() })
    }
    fn cancel(&mut self, tag: &str) {
        cancel(tag);
    }
    fn download(&mut self, url: &str, path: &str, title: &str, by_system: bool) -> i32 {
        let id = if by_system {
            system_download(&SystemDownload { url: url.into(), path: path.into(), title: title.into(), ..SystemDownload::default() })
        } else {
            download(&Download { url: url.into(), path: path.into(), title: title.into(), ..Download::default() })
        };
        download::id_for_dil(id)
    }
    fn cancel_download(&mut self, id: i32) {
        cancel_download(i64::from(id));
    }
}

/// Under Work.* at start (dil_init_modules). On Windows a launch by Task Scheduler
/// (`--dil-task`) or by BITS (`--dil-download-done`) runs what it was started for and ends
/// the process here, before any window is made.
pub fn install(cx: &mut Cx) {
    let files = rdil_ui::screen::platform::files_dir(cx).to_string();
    set_files_dir(&files);
    rdil_ui::screen::work::set_backend(cx, Some(Box::new(WorkBackend)));
    #[cfg(windows)]
    win32::run_launch();
    #[cfg(all(target_os = "linux", not(target_os = "android")))]
    linux::run_launch();
    #[cfg(target_os = "macos")]
    macos::run_launch();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sync(_cx: &mut Cx, t: &mut Task) -> Result {
        if t.data() == "now" { Result::Success } else { Result::Retry }
    }

    fn later(cx: &mut Cx, t: &mut Task) -> Result {
        // finished from a post, the way an rdil-net answer arrives
        let done = t.finisher();
        let poster = rdil_core::PostHost::posted(cx).poster();
        std::thread::spawn(move || poster.post(move |_cx: &mut Cx| done.finish(Result::Failure)));
        Result::Pending
    }

    #[test]
    fn a_task_runs_by_name_and_a_pending_one_is_waited_for() {
        assert!(register_task("sync", sync));
        assert!(register_task("later", later));
        assert_eq!(run("sync", "now", None), Result::Success);
        assert_eq!(run("sync", "", None), Result::Retry);
        assert_eq!(run("later", "", None), Result::Failure);
        assert_eq!(run("nobody", "", None), Result::Failure);
    }
}
