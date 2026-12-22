//! Downloads (DIL's dil_work_download.cpp): the system's downloader's
//! front, and download(), which is rdil-net inside the built-in task "dil.download",
//! resuming with Range where a stopped run left off. The app's DOWNLOADS (the `downloads`
//! feature); without it each answers 0 and says why.
//!
//! State, in rdil-work's directory (<files>/dil_work):
//!   dl-<id>.txt       a download() one's: state, received, total, path, error
//!   outstanding.txt   ids the app started and the hook has not yet heard end
//!
//! Beside a stopped download's <path>.part, <path>.part.meta holds the answer's ETag (or
//! Last-Modified): what the resumed run's If-Range carries, so a file that changed on the
//! server comes whole (200) rather than as a 206 of the new file appended to the old half.

use rdil_ui::Cx;
use std::sync::Mutex;

/// download()'s ids: [2^30, 2^31), apart from a system downloader's small ones.
pub const APP_BASE: i64 = 1 << 30;
pub(crate) const APP_END: i64 = 1 << 31;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DownloadState {
    /// no such id
    #[default]
    Unknown = 0,
    Queued = 1,
    Running = 2,
    /// waiting for a network, or retrying
    Paused = 3,
    Done = 4,
    Failed = 5,
}

impl DownloadState {
    fn from_i32(v: i32) -> DownloadState {
        match v {
            1 => DownloadState::Queued,
            2 => DownloadState::Running,
            3 => DownloadState::Paused,
            4 => DownloadState::Done,
            5 => DownloadState::Failed,
            _ => DownloadState::Unknown,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct DownloadStatus {
    pub id: i64,
    pub state: DownloadState,
    pub received: i64,
    /// -1 when the server did not say
    pub total: i64,
    pub path: String,
    /// why, when Failed
    pub error: String,
}

/// The system's downloader. `path`: Android, relative to the app's external files dir
/// ("Download/<name>" for the public folder); Windows, relative to the files dir, or
/// absolute.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SystemDownload {
    pub url: String,
    pub path: String,
    /// on the system's progress notification
    pub title: String,
    pub headers: Vec<(String, String)>,
    pub unmetered_only: bool,
    pub show_progress: bool,
    /// a task run when it finishes, even with the app closed; its data is
    /// "<id>\n<done|failed>\n<path>"
    pub on_done_task: String,
}

/// Through rdil-net, in a task: the app's own headers, no cookies, TLS pins, a resume
/// (Range), and a notification with a bar while it runs when the app has NOTIFICATIONS.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Download {
    pub url: String,
    /// absolute, or relative to the files dir
    pub path: String,
    /// the notification's; empty: none
    pub title: String,
    pub headers: Vec<(String, String)>,
    /// "sha256/..." as rdil-net's pins
    pub pins: Vec<String>,
    pub unmetered_only: bool,
    pub on_done_task: String,
}

fn sep() -> char {
    if cfg!(windows) { '\\' } else { '/' }
}

fn is_absolute(p: &str) -> bool {
    if cfg!(windows) {
        (p.len() > 2 && p.as_bytes()[1] == b':') || p.starts_with('\\') || p.starts_with('/')
    } else {
        p.starts_with('/')
    }
}

fn absolute(p: &str) -> String {
    if is_absolute(p) { p.to_string() } else { format!("{}{}{p}", crate::files_dir(), sep()) }
}

fn read_all(path: &str) -> String {
    std::fs::read(path).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default()
}

/// Written beside and moved over, so a reader in another process never sees half.
fn write_all(path: &str, text: &str) {
    let tmp = format!("{path}.tmp");
    if std::fs::write(&tmp, text).is_ok() {
        let _ = std::fs::rename(&tmp, path);
    }
}

fn file_size(p: &str) -> i64 {
    std::fs::metadata(p).map_or(-1, |m| m.len() as i64)
}

fn escape(s: &str) -> String {
    s.replace('%', "%25").replace('\n', "%0A").replace('\r', "%0D")
}

fn unescape(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%'
            && i + 2 < b.len()
            && let (Some(h), Some(l)) = ((b[i + 1] as char).to_digit(16), (b[i + 2] as char).to_digit(16))
        {
            out.push((h * 16 + l) as u8);
            i += 3;
            continue;
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[derive(Clone, Debug, Default, PartialEq)]
struct Job {
    id: i64,
    url: String,
    path: String,
    title: String,
    on_done: String,
    unmetered: bool,
    headers: Vec<(String, String)>,
    pins: Vec<String>,
}

fn encode(j: &Job) -> String {
    let mut s = format!("id={}\nurl={}\npath={}\ntitle={}\ndone={}\n", j.id, escape(&j.url), escape(&j.path), escape(&j.title), escape(&j.on_done));
    for (k, v) in &j.headers {
        s += &format!("h={}:{}\n", escape(k), escape(v));
    }
    for p in &j.pins {
        s += &format!("pin={}\n", escape(p));
    }
    s
}

#[cfg_attr(not(feature = "downloads"), allow(dead_code))]
fn decode(data: &str) -> Job {
    let mut j = Job::default();
    for l in data.lines() {
        let Some((k, v)) = l.split_once('=') else { continue };
        let v = unescape(v);
        match k {
            "id" => j.id = v.parse().unwrap_or(0),
            "url" => j.url = v,
            "path" => j.path = v,
            "title" => j.title = v,
            "done" => j.on_done = v,
            "pin" => j.pins.push(v),
            "h" => {
                if let Some((a, b)) = v.split_once(':') {
                    j.headers.push((a.to_string(), b.to_string()));
                }
            }
            _ => {}
        }
    }
    j
}

fn state_file(id: i64) -> String {
    format!("{}{}dl-{id}.txt", crate::state_dir(), sep())
}

fn write_state(id: i64, st: DownloadState, received: i64, total: i64, path: &str, error: &str) {
    write_all(&state_file(id), &format!("{}\n{received}\n{total}\n{}\n{}\n", st as i32, escape(path), escape(error)));
}

fn read_state(id: i64) -> DownloadStatus {
    let text = read_all(&state_file(id));
    let l: Vec<&str> = text.lines().collect();
    let mut s = DownloadStatus { id, ..DownloadStatus::default() };
    if l.len() < 4 {
        return s;
    }
    s.state = DownloadState::from_i32(l[0].parse().unwrap_or(0));
    s.received = l[1].parse().unwrap_or(0);
    s.total = l[2].parse().unwrap_or(-1);
    s.path = unescape(l[3]);
    if l.len() > 4 {
        s.error = unescape(l[4]);
    }
    s
}

pub(crate) fn job_data(id: i64, url: &str, path: &str) -> String {
    encode(&Job { id, url: url.into(), path: path.into(), ..Job::default() })
}

/// The .dil's int for an id: rdil-work's own are numbered to fit one, and a system
/// downloader's are small; one that somehow did not fit is 0, "not started".
pub(crate) fn id_for_dil(id: i64) -> i32 {
    if id > 0 && id < APP_END {
        return id as i32;
    }
    if id != 0 {
        rdil_core::log::error("dil.work", &format!("download: id {id} does not fit a .dil's int; answered as 0"));
    }
    0
}

fn unavailable() -> Option<&'static str> {
    if !cfg!(feature = "downloads") {
        return Some("the app was built without the downloads feature (DOWNLOADS)");
    }
    crate::backend::unavailable_reason()
}

static OUTSTANDING: Mutex<()> = Mutex::new(());

fn outstanding_file() -> String {
    format!("{}{}outstanding.txt", crate::state_dir(), sep())
}

fn outstanding() -> Vec<i64> {
    read_all(&outstanding_file()).lines().filter_map(|l| l.parse().ok()).collect()
}

fn write_outstanding(ids: &[i64]) {
    write_all(&outstanding_file(), &ids.iter().map(|i| format!("{i}\n")).collect::<String>());
}

pub(crate) fn remember_download(id: i64) {
    let _hold = OUTSTANDING.lock().unwrap_or_else(|p| p.into_inner());
    let mut ids = outstanding();
    ids.push(id);
    write_outstanding(&ids);
}

/// Its id (> 0), or 0 when it could not be queued.
pub fn system_download(d: &SystemDownload) -> i64 {
    if let Some(why) = unavailable() {
        rdil_core::log::error("dil.work", &format!("system_download: {why}"));
        return 0;
    }
    #[cfg(windows)]
    let id = crate::win32::system_download(d);
    #[cfg(target_os = "android")]
    let id = crate::android::system_download(d);
    #[cfg(not(any(windows, target_os = "android")))]
    let id = {
        let _ = d;
        0
    };
    if id > 0 {
        remember_download(id);
    }
    id
}

/// Its id (> 0), or 0 when it could not be scheduled.
pub fn download(d: &Download) -> i64 {
    if let Some(why) = unavailable() {
        rdil_core::log::error("dil.work", &format!("download: {why}"));
        return 0;
    }
    if d.url.is_empty() || d.path.is_empty() {
        return 0;
    }
    let ms = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |t| t.as_millis() as i64);
    let span = APP_END - APP_BASE;
    let mut id = APP_BASE + ms % span;
    let mut tried = 0;
    while tried < span && file_size(&state_file(id)) >= 0 {
        id = if id + 1 < APP_END { id + 1 } else { APP_BASE };
        tried += 1;
    }
    let j = Job { id, url: d.url.clone(), path: absolute(&d.path), title: d.title.clone(), on_done: d.on_done_task.clone(), unmetered: d.unmetered_only, headers: d.headers.clone(), pins: d.pins.clone() };
    write_state(id, DownloadState::Queued, 0, -1, &j.path, "");
    let tag = format!("dil.download:{id}");
    let q = crate::Request { task: "dil.download".into(), tag: tag.clone(), data: encode(&j), network: true, unmetered: d.unmetered_only, ..crate::Request::default() };
    if !crate::backend::schedule(&q, &tag) {
        write_state(id, DownloadState::Failed, 0, -1, &j.path, "could not be scheduled");
        return 0;
    }
    remember_download(id);
    id
}

/// Either kind, by id: what the system (or the task) last said.
pub fn download_status(id: i64) -> DownloadStatus {
    if id >= APP_BASE {
        return read_state(id);
    }
    if id > 0 {
        #[cfg(windows)]
        return crate::win32::system_status(id);
        #[cfg(target_os = "android")]
        return crate::android::system_status(id);
    }
    DownloadStatus { id, ..DownloadStatus::default() }
}

/// Stops one and removes its partial file.
pub fn cancel_download(id: i64) {
    if id >= APP_BASE {
        let s = read_state(id);
        crate::backend::cancel(&format!("dil.download:{id}"));
        if !s.path.is_empty() {
            for ext in [".part", ".part.new", ".part.meta"] {
                let _ = std::fs::remove_file(format!("{}{ext}", s.path));
            }
        }
        write_state(id, DownloadState::Failed, 0, -1, &s.path, "cancelled");
        return;
    }
    if id > 0 {
        #[cfg(windows)]
        crate::win32::system_cancel(id);
        #[cfg(target_os = "android")]
        crate::android::system_cancel(id);
    }
}

type Hook = fn(&mut Cx, &DownloadStatus);
static HOOK: Mutex<Option<Hook>> = Mutex::new(None);

/// What ended, told to the hook: on the frame thread, once a second while any is out, and
/// at once for one that ended while the app was away.
fn poll(cx: &mut Cx) {
    let Some(hook) = *HOOK.lock().unwrap_or_else(|p| p.into_inner()) else { return };
    let mut ended = Vec::new();
    {
        let _hold = OUTSTANDING.lock().unwrap_or_else(|p| p.into_inner());
        let ids = outstanding();
        let mut keep = Vec::new();
        for id in &ids {
            let s = download_status(*id);
            if matches!(s.state, DownloadState::Done | DownloadState::Failed | DownloadState::Unknown) {
                ended.push(s);
            } else {
                keep.push(*id);
            }
        }
        if keep.len() != ids.len() {
            write_outstanding(&keep);
        }
    }
    for s in ended.iter().filter(|s| s.state != DownloadState::Unknown) {
        hook(cx, s);
    }
}

/// Called on the frame thread when a download the app started reaches Done or Failed
/// while it runs -- or on the first frame after, for one that finished while it was away.
pub fn set_download_hook(cx: &mut Cx, hook: Option<Hook>) {
    let first = std::mem::replace(&mut *HOOK.lock().unwrap_or_else(|p| p.into_inner()), hook).is_none();
    if hook.is_some() && first {
        rdil_core::timer::after(cx, 0.0, poll);
        rdil_core::timer::every(cx, 1000.0, poll);
    }
}

// ---- the task ----

#[cfg(feature = "downloads")]
mod task {
    use super::*;
    use crate::{Result, Task};
    use std::fs::OpenOptions;
    use std::io::Write;
    use std::sync::Arc;

    fn meta_of(part: &str) -> String {
        format!("{part}.meta")
    }

    fn append(from: &str, to: &str) -> bool {
        let Ok(bytes) = std::fs::read(from) else { return false };
        OpenOptions::new().append(true).create(true).open(to).and_then(|mut f| f.write_all(&bytes)).is_ok()
    }

    struct Run {
        job: Job,
        file: Option<std::fs::File>,
        had: i64,
        got: i64,
        total: i64,
        write_failed: bool,
        part: String,
        fresh: String,
        last: Option<std::time::Instant>,
        handle: Option<rdil_net::Handle>,
    }

    fn range_from(r: &rdil_net::Response, at: i64) -> bool {
        let v = r.headers.value("Content-Range"); // "bytes 100-199/200"
        if v.is_empty() {
            return true;
        }
        v.find(|c: char| c.is_ascii_digit()).and_then(|p| v[p..].split(|c: char| !c.is_ascii_digit()).next()?.parse::<i64>().ok()) == Some(at)
    }

    fn extend_part(run: &Run) -> bool {
        if append(&run.fresh, &run.part) {
            return true;
        }
        let _ = std::fs::remove_file(&run.part);
        let _ = std::fs::remove_file(meta_of(&run.part));
        false
    }

    fn remember_validator(r: &rdil_net::Response, part: &str) {
        let mut v = r.headers.value("ETag");
        if v.starts_with("W/") {
            v.clear();
        }
        if v.is_empty() {
            v = r.headers.value("Last-Modified");
        }
        if v.is_empty() {
            let _ = std::fs::remove_file(meta_of(part));
        } else {
            write_all(&meta_of(part), &v);
        }
    }

    fn announce(cx: &mut Cx, j: &Job, st: DownloadState, received: i64, total: i64) {
        if j.title.is_empty() {
            return;
        }
        use rdil_ui::screen::notify as n;
        let id = 0x6000_0000 | (j.id & 0x0fff_ffff) as i32;
        let mut note = n::Notification { id, channel: "downloads".into(), title: j.title.clone(), silent: true, ..n::Notification::default() };
        match st {
            DownloadState::Running => {
                note.ongoing = true;
                if total > 0 {
                    note.progress = (received * 1000 / total) as i32;
                    note.progress_max = 1000;
                    note.body = format!("{}%", received * 100 / total);
                } else {
                    note.progress = -2;
                }
            }
            DownloadState::Done => note.body = "Done".into(),
            DownloadState::Failed => note.body = "Failed".into(),
            _ => {
                n::cancel(cx, id); // paused: it will be back
                return;
            }
        }
        if n::has_backend(cx) {
            n::show_notification(cx, &note);
        }
    }

    fn run_done_task(j: &Job, ok: bool, path: &str) {
        if j.on_done.is_empty() {
            return;
        }
        crate::schedule(&crate::Request { task: j.on_done.clone(), tag: format!("dil.download.done:{}", j.id), data: format!("{}\n{}\n{path}", j.id, if ok { "done" } else { "failed" }), persisted: false, ..crate::Request::default() });
    }

    pub(super) fn download_task(cx: &mut Cx, t: &mut Task) -> Result {
        let j = decode(t.data());
        if j.url.is_empty() || j.path.is_empty() || j.id == 0 {
            return Result::Failure;
        }
        let part = format!("{}.part", j.path);
        let had = file_size(&part).max(0);
        let fresh = if had > 0 { format!("{part}.new") } else { part.clone() };
        let Ok(file) = std::fs::File::create(&fresh) else {
            write_state(j.id, DownloadState::Failed, 0, -1, &j.path, &format!("cannot write {fresh}"));
            return Result::Failure;
        };
        write_state(j.id, DownloadState::Running, had, -1, &j.path, "");
        announce(cx, &j, DownloadState::Running, had, -1);
        let mut q = rdil_net::Request::new(rdil_net::Method::Get, j.url.clone());
        for (k, v) in &j.headers {
            q = q.header(k, v);
        }
        for p in &j.pins {
            q = q.pin(p);
        }
        q.use_cookies = false;
        if had > 0 {
            q = q.header("Range", &format!("bytes={had}-"));
            let v = read_all(&meta_of(&part));
            if !v.is_empty() {
                q = q.header("If-Range", &v);
            }
        }
        let run = Arc::new(Mutex::new(Run { job: j, file: Some(file), had, got: 0, total: -1, write_failed: false, part, fresh, last: None, handle: None }));
        let r1 = run.clone();
        q.on_chunk = Some(Arc::new(Mutex::new(move |_cx: &mut Cx, data: &[u8]| {
            let mut r = r1.lock().unwrap_or_else(|p| p.into_inner());
            let wrote = r.file.as_mut().is_some_and(|f| f.write_all(data).is_ok());
            if !wrote && r.file.is_some() {
                r.file = None;
                r.write_failed = true;
                if let Some(h) = &r.handle {
                    h.cancel();
                }
            }
            r.got += data.len() as i64;
        })));
        let r2 = run.clone();
        q.on_progress = Some(Arc::new(Mutex::new(move |cx: &mut Cx, p: &rdil_net::Progress| {
            let (job, got, total) = {
                let mut r = r2.lock().unwrap_or_else(|e| e.into_inner());
                let base = if r.had > 0 && p.status == 200 { 0 } else { r.had };
                if p.to_receive > 0 {
                    r.total = base + p.to_receive;
                }
                let now = std::time::Instant::now();
                if r.last.is_some_and(|l| now - l < std::time::Duration::from_secs(1)) {
                    return;
                }
                r.last = Some(now);
                (r.job.clone(), base + r.got, r.total)
            };
            write_state(job.id, DownloadState::Running, got, total, &job.path, "");
            announce(cx, &job, DownloadState::Running, got, total);
        })));
        let done = t.finisher();
        let r3 = run.clone();
        let handle = rdil_net::send(cx, q, move |cx, resp| {
            let mut run = r3.lock().unwrap_or_else(|e| e.into_inner());
            run.file = None;
            let j = run.job.clone();
            let seen = read_state(j.id);
            let rm = |p: &str| {
                let _ = std::fs::remove_file(p);
            };
            if seen.state == DownloadState::Failed && seen.error == "cancelled" {
                rm(&run.part);
                rm(&run.fresh);
                rm(&meta_of(&run.part));
                done.finish(Result::Failure);
                return;
            }
            if run.write_failed {
                rm(&run.fresh);
                rm(&run.part);
                rm(&meta_of(&run.part));
                write_state(j.id, DownloadState::Paused, 0, -1, &j.path, "the download could not be written (disk full?)");
                announce(cx, &j, DownloadState::Paused, 0, -1);
                done.finish(Result::Retry);
                return;
            }
            let (mut whole, mut restart) = (false, false);
            if resp.ok() {
                if run.had > 0 && resp.status == 206 {
                    if range_from(resp, run.had) {
                        whole = extend_part(&run);
                    } else {
                        rm(&run.part);
                        rm(&meta_of(&run.part));
                    }
                    rm(&run.fresh);
                } else if run.had > 0 {
                    whole = std::fs::rename(&run.fresh, &run.part).is_ok(); // the whole body again
                } else {
                    whole = true;
                }
            } else if resp.status == 416 && run.had > 0 {
                rm(&run.fresh);
                let cr = resp.headers.value("Content-Range");
                match cr.find("*/") {
                    Some(star) if cr[star + 2..].trim().parse::<i64>().ok() != Some(run.had) => {
                        rm(&run.part);
                        rm(&meta_of(&run.part));
                        restart = true;
                    }
                    _ => whole = true,
                }
            }
            if whole && std::fs::rename(&run.part, &j.path).is_ok() {
                rm(&meta_of(&run.part));
                let size = file_size(&j.path);
                write_state(j.id, DownloadState::Done, size, size, &j.path, "");
                announce(cx, &j, DownloadState::Done, size, size);
                run_done_task(&j, true, &j.path);
                done.finish(Result::Success);
                return;
            }
            if run.had > 0 {
                if resp.status == 206 && !resp.ok() && range_from(resp, run.had) {
                    extend_part(&run);
                } else if resp.status == 200 && run.got > 0 && std::fs::rename(&run.fresh, &run.part).is_ok() {
                    remember_validator(resp, &run.part);
                }
                rm(&run.fresh);
            } else if resp.status != 200 {
                rm(&run.part);
                rm(&meta_of(&run.part));
            } else {
                remember_validator(resp, &run.part); // the .part kept for the next run is this answer's
            }
            let final_ = !restart && resp.error == rdil_net::Error::None && (400..500).contains(&resp.status) && resp.status != 408 && resp.status != 429;
            if final_ {
                rm(&run.part);
                rm(&meta_of(&run.part));
                write_state(j.id, DownloadState::Failed, 0, -1, &j.path, &format!("HTTP {}", resp.status));
                announce(cx, &j, DownloadState::Failed, 0, -1);
                run_done_task(&j, false, &j.path);
                done.finish(Result::Failure);
                return;
            }
            write_state(j.id, DownloadState::Paused, file_size(&run.part).max(0), run.total, &j.path, &resp.message);
            announce(cx, &j, DownloadState::Paused, 0, -1);
            done.finish(Result::Retry);
        });
        run.lock().unwrap_or_else(|e| e.into_inner()).handle = Some(handle.clone());
        t.on_stop(move |_cx| handle.cancel());
        Result::Pending
    }
}

/// "dil.download", registered with the first lookup.
pub(crate) fn register_builtin() {
    #[cfg(feature = "downloads")]
    {
        static ONCE: std::sync::Once = std::sync::Once::new();
        ONCE.call_once(|| {
            crate::register_task("dil.download", task::download_task);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_job_reads_back() {
        let j = Job { id: APP_BASE + 5, url: "https://x/a b".into(), path: "C:\\d\\f%.bin".into(), title: "T\nU".into(), on_done: "after".into(), unmetered: false, headers: vec![("Auth".into(), "a:b".into())], pins: vec!["sha256/x=".into()] };
        assert_eq!(decode(&encode(&j)), j);
        assert_eq!(id_for_dil(APP_BASE + 5), (APP_BASE + 5) as i32);
        assert_eq!(id_for_dil(APP_END), 0);
    }
}
