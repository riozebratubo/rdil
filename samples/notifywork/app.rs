//! The C++ namespace `app` of notifywork, converted by dil2rdil (D77): what it could not
//! translate is `rdil::todo_cxx!` with the C++ above it, and dil2rdil-report.md lists it.

#![allow(dead_code, unused_imports, unused_parens, unused_assignments, non_snake_case, non_upper_case_globals, clippy::all)]

/// C++: `app::State` (dil2rdil)
#[derive(Clone)]
pub struct State {
    pub log: String,
    pub token: String,
    pub download: i64,
    pub refresh: rdil_core::TimerHandle,
    /// permission asked for: the next change of permitted() is logged
    pub asked: bool,
    pub was_permitted: bool,
}

#[allow(unreachable_code)]
impl Default for State {
    fn default() -> Self {
        State {
            log: String::new(),
            token: String::new(),
            download: 0,
            refresh: Default::default(),
            asked: false,
            was_permitted: false,
        }
    }
}

/// C++: `app::log_path` (dil2rdil)
#[allow(unused_mut, unused_variables, unreachable_code, clippy::all)]
pub fn log_path() -> String {
    // (the work module's files directory: a task may run with no screen to ask)
    let dir = rdil_work::files_dir();
    if cfg!(windows) { format!("{dir}\\notifywork.log") } else { format!("{dir}/notifywork.log") }
}

/// C++: `app::log` (dil2rdil)
#[allow(unused_mut, unused_variables, unreachable_code, clippy::all)]
pub fn log(who: &str, text: &str) {
    // One line, stamped with the wall clock and which process wrote it.
    let now = rdil_text::date::now();
    let stamp = format!("{:02}:{:02}:{:02}", now.hours(), now.minutes(), now.seconds());
    use std::io::Write as _;
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(crate::app::log_path()) {
        let _ = writeln!(f, "{stamp} {who}  {text}");
    }
}

/// C++: `app::tail` (dil2rdil)
#[allow(unused_mut, unused_variables, unreachable_code, clippy::all)]
pub fn tail() -> String {
    // The last ~40 lines, newest first.
    let all = std::fs::read(crate::app::log_path()).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
    let lines: Vec<&str> = all.split('\n').filter(|l| !l.is_empty()).collect();
    let mut out = String::new();
    for l in lines.iter().rev().take(40) {
        out.push_str(l);
        out.push('\n');
    }
    out
}

/// C++: `app::now_ms` (dil2rdil)
#[allow(unused_mut, unused_variables, unreachable_code, clippy::all)]
pub fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
}

/// C++: `app::state_name` (dil2rdil)
#[allow(unused_mut, unused_variables, unreachable_code, clippy::all)]
pub fn state_name(mut s: rdil_work::DownloadState) -> String {
    match s.clone() {
        rdil_work::DownloadState::Queued => {
            return "queued".to_string();
        }
        rdil_work::DownloadState::Running => {
            return "running".to_string();
        }
        rdil_work::DownloadState::Paused => {
            return "paused".to_string();
        }
        rdil_work::DownloadState::Done => {
            return "done".to_string();
        }
        rdil_work::DownloadState::Failed => {
            return "failed".to_string();
        }
        _ => {
            return "unknown".to_string();
        }
    }
}

/// C++: `app::refresh`, for NotifyWork (dil2rdil)
#[allow(unused_mut, unused_variables, unreachable_code, clippy::all)]
pub fn refresh(s: &mut crate::notifywork::NotifyWorkNative<'_>) {
    crate::app::STATE.with_borrow_mut(|state| state.log = crate::app::tail());
    crate::app::STATE.with_borrow_mut(|state| s.set_log_text(state.log.clone()));
    let permitted = rdil_notify::permitted(s.cx());
    let said = crate::app::STATE.with_borrow_mut(|state| {
        let said = state.asked && permitted != state.was_permitted;
        state.was_permitted = permitted;
        if said {
            state.asked = false;
        }
        said
    });
    if said {
        crate::app::log("ui ", if permitted { "notifications: granted" } else { "notifications: refused" });
    }
    s.set_permitted(permitted);
    { let dil_v2 = rdil_notify::can_schedule_exact(s.cx()); s.set_exact(dil_v2) };
    s.set_ping_scheduled(rdil_work::scheduled("ping-every".to_string().as_str()));
    crate::app::STATE.with_borrow_mut(|state| s.set_token(state.token.clone()));
    if crate::app::STATE.with_borrow_mut(|state| state.download != 0) {
        let mut d = crate::app::STATE.with_borrow_mut(|state| rdil_work::download_status(state.download));
        let mut line: String = String::new();
        line = format!("#{} {}  {} / {}", d.id, crate::app::state_name(d.state.clone()).as_str(), d.received, d.total);
        s.set_download_line(line.clone());
    }
}

/// C++: `app::init`, for NotifyWork (dil2rdil)
#[allow(unused_mut, unused_variables, unreachable_code, clippy::all)]
pub fn init(s: &mut crate::notifywork::NotifyWorkNative<'_>) {
    rdil_notify::create_channel(s.cx(), &rdil_notify::Channel { id: "default".into(), name: "Probe".into(), description: "Everything the probe posts".into(), importance: rdil_notify::Importance::Default });
    rdil_notify::create_channel(s.cx(), &rdil_notify::Channel { id: "downloads".into(), name: "Downloads".into(), description: "Progress of the probe's downloads".into(), importance: rdil_notify::Importance::Low });
    let screen = s.me();
    let t = rdil_core::timer::every(s.cx(), 1000.0, move |cx: &mut rdil_ui::Cx| screen.with(cx, |s| crate::app::refresh(s)));
    crate::app::STATE.with_borrow_mut(|state| state.refresh = t);
    crate::app::refresh(s);
}

/// C++: `app::ask_permission`, for NotifyWork (dil2rdil)
#[allow(unused_mut, unused_variables, unreachable_code, clippy::all)]
pub fn ask_permission(s: &mut crate::notifywork::NotifyWorkNative<'_>) {
    // (rdil's request answers through permitted(), which refresh() reads every second; the
    // answer is logged by the first refresh that sees it change)
    rdil_notify::request_permission(s.cx());
    crate::app::STATE.with_borrow_mut(|state| state.asked = true);
}

/// C++: `app::notify_now` (dil2rdil)
#[allow(unused_mut, unused_variables, unreachable_code, clippy::all)]
pub fn notify_now(cx: &mut rdil_ui::Cx) {
    let mut n = rdil_notify::Notification::default();
    n.title = "Hello from DIL".to_string();
    n.body = "Posted at once. Tap it: the payload comes back to the screen.".to_string();
    n.payload = format!("now:{}", crate::app::now_ms().to_string().as_str());
    let mut id: i32 = rdil_notify::show(cx, &n);
    crate::app::log("ui ", &(format!("shown #{}", id.to_string().as_str())));
}

/// C++: `app::notify_in` (dil2rdil)
#[allow(unused_mut, unused_variables, unreachable_code, clippy::all)]
pub fn notify_in(cx: &mut rdil_ui::Cx, mut seconds: i32, mut repeat: bool) {
    let mut n = rdil_notify::Notification::default();
    n.title = (if repeat { "Every minute" } else { "Scheduled" }).to_string();
    n.body = format!("Set {} s ago -- close the app first to see it arrive anyway.", seconds.to_string().as_str());
    n.payload = format!("scheduled:{}", seconds.to_string().as_str());
    let mut id: i32 = rdil_notify::schedule(cx, &n, crate::app::now_ms() + (((seconds) as i64) * 1000), (if repeat { 60000 } else { 0 }) as i64);
    crate::app::log("ui ", &(format!("scheduled #{} in {} s{}", id.to_string().as_str(), seconds.to_string().as_str(), (if repeat { ", every minute" } else { "" }))));
}

/// C++: `app::progress_demo` (dil2rdil)
#[allow(unused_mut, unused_variables, unreachable_code, clippy::all)]
pub fn progress_demo(cx: &mut rdil_ui::Cx) {
    // Five updates of one notification, a second apart, the same id each time.
    thread_local! {
        static STEP: std::cell::Cell<i32> = const { std::cell::Cell::new(0) };
        static T: std::cell::RefCell<rdil_core::TimerHandle> = std::cell::RefCell::new(rdil_core::TimerHandle::default());
    }
    STEP.with(|s| s.set(0));
    let t = rdil_core::timer::every(cx, 1000.0, |cx: &mut rdil_ui::Cx| {
        let step = STEP.with(std::cell::Cell::get);
        let mut n = rdil_notify::Notification::default();
        n.id = 4242;
        n.channel = "downloads".into();
        n.title = "Working".into();
        n.progress = step * 25;
        n.progress_max = 100;
        n.ongoing = step < 4;
        n.silent = true;
        n.body = if step < 4 { format!("{}%", step * 25) } else { "Done".into() };
        rdil_notify::show(cx, &n);
        STEP.with(|s| s.set(step + 1));
        if step + 1 > 4 {
            let h = T.with_borrow(|t| t.clone());
            rdil_core::timer::TimerHost::timers(cx).cancel(h);
        }
    });
    T.with_borrow_mut(|h| *h = t);
}

/// C++: `app::schedule_ping` (dil2rdil)
#[allow(unused_mut, unused_variables, unreachable_code, clippy::all)]
pub fn schedule_ping(mut periodic: bool) {
    let mut r = rdil_work::Request::default();
    r.task = "ping".to_string();
    r.data = (if periodic { "every 15 min" } else { "once, in 30 s" }).to_string();
    r.network = true;
    if periodic {
        r.tag = "ping-every".to_string();
        r.period_ms = (15 * 60) * 1000;
    } else {
        r.tag = "ping-once".to_string();
        r.delay_ms = 30000;
    }
    crate::app::log("ui ", &(format!("{}{}): {}", ("schedule ping (".to_string()).as_str(), &r.data, (if rdil_work::schedule(&r) { "ok" } else { "refused" }))));
}

/// C++: `app::cancel_ping` (dil2rdil)
#[allow(unused_mut, unused_variables, unreachable_code, clippy::all)]
pub fn cancel_ping() {
    rdil_work::cancel("ping-every".to_string().as_str());
    rdil_work::cancel("ping-once".to_string().as_str());
    crate::app::log("ui ", &("ping cancelled".to_string()));
}

/// C++: `app::run_ping_here` (dil2rdil)
#[allow(unused_mut, unused_variables, unreachable_code, clippy::all)]
pub fn run_ping_here() {
    crate::app::log("ui ", "running ping in this process...");
    let r = rdil_work::run("ping", "in-process", None);
    crate::app::log("ui ", &format!("ping in-process: {}", r as i32));
}

/// C++: `app::start_download` (dil2rdil)
#[allow(unused_mut, unused_variables, unreachable_code, clippy::all)]
pub fn start_download(mut system: bool) {
    let mut url: String = "https://speed.cloudflare.com/__down?bytes=20971520".to_string();
    if system {
        let mut d = rdil_work::SystemDownload::default();
        d.url = url.clone();
        d.path = "probe-system.bin".to_string();
        d.title = "Probe download (system)".to_string();
        d.on_done_task = "download-done".to_string();
        crate::app::STATE.with_borrow_mut(|state| state.download = rdil_work::system_download(&d));
    } else {
        let mut d = rdil_work::Download::default();
        d.url = url.clone();
        d.path = "probe-app.bin".to_string();
        d.title = "Probe download (dil::net)".to_string();
        d.on_done_task = "download-done".to_string();
        crate::app::STATE.with_borrow_mut(|state| state.download = rdil_work::download(&d));
    }
    crate::app::STATE.with_borrow_mut(|state| crate::app::log("ui ", &(format!("{} download #{}", ((if system { "system" } else { "app" }).to_string()).as_str(), state.download.to_string().as_str()))));
}

/// C++: `app::cancel_download` (dil2rdil)
#[allow(unused_mut, unused_variables, unreachable_code, clippy::all)]
pub fn cancel_download() {
    if crate::app::STATE.with_borrow_mut(|state| state.download != 0) {
        crate::app::STATE.with_borrow_mut(|state| rdil_work::cancel_download(state.download));
    }
    crate::app::log("ui ", &("download cancelled".to_string()));
}

/// C++: `app::clear_log` (dil2rdil)
#[allow(unused_mut, unused_variables, unreachable_code, clippy::all)]
pub fn clear_log() {
    let _ = std::fs::write(crate::app::log_path(), b"");
}

// C++: the global `app::state` (dil2rdil). Borrowed for one expression at a time:
// `crate::app::STATE.with_borrow_mut(|state| ..)`.
thread_local! {
    pub static STATE: std::cell::RefCell<crate::app::State> = std::cell::RefCell::new(crate::app::State::default());
}
