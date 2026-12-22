//! rdil-alarm: an alarm clock's alarm (DIL's dil/alarm; the app's ALARMS,
//! the facade's `alarms` feature): exact, it wakes the device, shows the app over the lock
//! screen, and runs the app's own task with the process gone.
//!
//! ```ignore
//! rdil_alarm::set(&Alarm { id: 1, at_unix_ms, title: "Alarm".into(), body: "07:00 · Work".into(),
//!     payload: "an app's files".into(), task: "an app's file".into(),
//!     actions: vec![Action::new("snooze", "Snooze"), Action::new("dismiss", "Dismiss")], ..Default::default() });
//! rdil_work::register_task("an app's file", |cx, t| { start_ringing(cx, t.data()); Result::Pending });
//! rdil_alarm::set_fired_hook(cx, Some(|cx, f| show_ring_page(cx, &f.payload)));
//! rdil_alarm::set_action_hook(cx, Some(|cx, a| if a.action == "snooze" { snooze(cx) } else { dismiss(cx) }));
//! ```
//!
//! - Android: AlarmManager.setAlarmClock(); a receiver starts DilAlarmService, a foreground
//!   service that posts the alarm's notification with a full-screen intent, takes a wake
//!   lock, loads libmain.so and runs the task on a thread of its own (android.rs).
//! - Windows: a Task Scheduler task that wakes the machine and starts the exe with
//!   `--dil-alarm <id>`: the alarm's toast goes up and the running instance rings it; with
//!   none, that launch is the app, with no window until a tap on the toast asks for one,
//!   and it quits when the ring is over (win32.rs).
//! - Linux: a systemd user timer starting the program with `--dil-alarm <id>`, as Windows'
//!   task does, but without waking a sleeping machine; the notification is critical, with
//!   its buttons (linux.rs).
//! - the Mac: a LaunchAgent starting the program with `--dil-alarm <id>` (rdil-sys's
//!   launchd.rs), handed to the instance over its message port; the notification is
//!   time-sensitive, with its buttons (macos.rs).
//! - elsewhere set() answers false and the app falls back to what it has.

use rdil_ui::Cx;
use std::sync::Mutex;

#[cfg(target_os = "android")]
pub mod android;
#[cfg(windows)]
pub mod win32;
#[cfg(all(target_os = "linux", not(target_os = "android")))]
pub mod linux;
#[cfg(target_os = "macos")]
pub mod macos;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Action {
    /// what the hook hears: "snooze"
    pub id: String,
    /// the button: "Snooze"
    pub label: String,
}

impl Action {
    pub fn new(id: &str, label: &str) -> Action {
        Action { id: id.into(), label: label.into() }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Alarm {
    /// the app's, not 0 (refused); the same id again replaces
    pub id: i32,
    /// milliseconds since 1970, UTC
    pub at_unix_ms: i64,
    pub title: String,
    pub body: String,
    /// handed to the task (Task::data()), the hooks and the tap
    pub payload: String,
    /// the registered task that rings
    pub task: String,
    /// Android: a channel with no sound of its own, high importance
    pub channel: String,
    /// up to three buttons
    pub actions: Vec<Action>,
}

impl Default for Alarm {
    fn default() -> Alarm {
        Alarm { id: 0, at_unix_ms: 0, title: String::new(), body: String::new(), payload: String::new(), task: "alarm".into(), channel: "alarm.ring".into(), actions: Vec::new() }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Fired {
    pub id: i32,
    pub payload: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Acted {
    pub id: i32,
    /// the Action's id
    pub action: String,
    pub payload: String,
}

// ---- the hooks, and what came before them ----

type FiredHook = fn(&mut Cx, &Fired);
type ActedHook = fn(&mut Cx, &Acted);

struct Hooks {
    fired: Option<FiredHook>,
    acted: Option<ActedHook>,
    waiting_fired: Vec<Fired>,
    waiting_acted: Vec<Acted>,
    poster: Option<rdil_core::post::Poster<Cx>>,
}

static HOOKS: Mutex<Hooks> = Mutex::new(Hooks { fired: None, acted: None, waiting_fired: Vec::new(), waiting_acted: Vec::new(), poster: None });

fn hooks<R>(f: impl FnOnce(&mut Hooks) -> R) -> R {
    f(&mut HOOKS.lock().unwrap_or_else(|p| p.into_inner()))
}

/// On the frame thread: what is waiting, to the hooks that are set.
fn drain(cx: &mut Cx) {
    let (fh, ah, fired, acted) = hooks(|h| {
        let fired = if h.fired.is_some() { std::mem::take(&mut h.waiting_fired) } else { Vec::new() };
        let acted = if h.acted.is_some() { std::mem::take(&mut h.waiting_acted) } else { Vec::new() };
        (h.fired, h.acted, fired, acted)
    });
    if let Some(f) = fh {
        for x in &fired {
            f(cx, x);
        }
    }
    if let Some(a) = ah {
        for x in &acted {
            a(cx, x);
        }
    }
    if !fired.is_empty() || !acted.is_empty() {
        cx.tree.want_next_frame();
    }
}

fn post_drain() {
    if let Some(p) = hooks(|h| h.poster.clone()) {
        p.post(drain);
    }
}

/// When an alarm fell due and its task is starting. One that arrives before a hook is
/// set is kept.
pub fn set_fired_hook(cx: &mut Cx, hook: Option<FiredHook>) {
    hooks(|h| h.fired = hook);
    drain(cx);
}

/// When one of its buttons was pressed.
pub fn set_action_hook(cx: &mut Cx, hook: Option<ActedHook>) {
    hooks(|h| h.acted = hook);
    drain(cx);
}

/// For backends: an alarm fell due (any thread).
pub fn deliver_fired(f: Fired) {
    hooks(|h| h.waiting_fired.push(f));
    post_drain();
}

/// For backends: a button was pressed (any thread).
pub fn deliver_acted(a: Acted) {
    hooks(|h| h.waiting_acted.push(a));
    post_drain();
}

// ---- the front ----

fn available() -> bool {
    #[cfg(windows)]
    return true;
    #[cfg(all(target_os = "linux", not(target_os = "android")))]
    return rdil_dbus::systemd::available();
    #[cfg(target_os = "macos")]
    return macos::available();
    #[cfg(target_os = "android")]
    return android::available();
    #[cfg(not(any(windows, target_os = "android", target_os = "linux", target_os = "macos")))]
    false
}

/// Arms it. False when this platform (or this build) has none: the log says.
pub fn set(a: &Alarm) -> bool {
    if !available() {
        rdil_core::log::info("dil.alarm", "set: no alarm clock in this build (ALARMS); the app's own fallback applies");
        return false;
    }
    #[cfg(windows)]
    return win32::set(a);
    #[cfg(target_os = "android")]
    return android::set(a);
    #[cfg(all(target_os = "linux", not(target_os = "android")))]
    return linux::set(a);
    #[cfg(target_os = "macos")]
    return macos::set(a);
    #[cfg(not(any(windows, target_os = "android", target_os = "linux", target_os = "macos")))]
    {
        let _ = a;
        false
    }
}

pub fn cancel(id: i32) {
    #[cfg(windows)]
    win32::cancel(id);
    #[cfg(target_os = "android")]
    android::cancel(id);
    #[cfg(all(target_os = "linux", not(target_os = "android")))]
    linux::cancel(id);
    #[cfg(target_os = "macos")]
    macos::cancel(id);
    let _ = id;
}

pub fn cancel_all() {
    #[cfg(windows)]
    win32::cancel_all();
    #[cfg(target_os = "android")]
    android::cancel_all();
    #[cfg(all(target_os = "linux", not(target_os = "android")))]
    linux::cancel_all();
    #[cfg(target_os = "macos")]
    macos::cancel_all();
}

/// Android 14+: whether the system will open the app over the lock screen for an alarm.
/// True elsewhere.
pub fn can_use_full_screen() -> bool {
    #[cfg(target_os = "android")]
    return android::can_use_full_screen();
    #[cfg(not(target_os = "android"))]
    true
}

pub fn open_full_screen_settings() {
    #[cfg(target_os = "android")]
    android::open_full_screen_settings();
}

/// Android: the activity stays over the lock screen until this says false (when the ring
/// is over). Nothing elsewhere.
pub fn show_over_lock_screen(on: bool) {
    #[cfg(target_os = "android")]
    android::show_over_lock_screen(on);
    let _ = on;
}

/// Takes the alarm's notification down (a ring the app ended from a screen).
pub fn dismiss_notification(id: i32) {
    #[cfg(windows)]
    win32::remove_toast(id);
    #[cfg(target_os = "android")]
    android::dismiss_notification(id);
    #[cfg(all(target_os = "linux", not(target_os = "android")))]
    linux::remove_notification(id);
    #[cfg(target_os = "macos")]
    macos::remove_notification(id);
    let _ = id;
}

/// At start (dil_init_modules): the hooks' poster, and on Windows a launch by Task
/// Scheduler for an alarm -- handed to the instance already running (this process ends),
/// or rung by this one, its window hidden until a tap shows it.
pub fn install(cx: &mut Cx) {
    let poster = rdil_core::PostHost::posted(cx).poster();
    hooks(|h| h.poster = Some(poster));
    #[cfg(windows)]
    win32::install(cx);
    #[cfg(all(target_os = "linux", not(target_os = "android")))]
    linux::install(cx);
    #[cfg(target_os = "macos")]
    macos::install(cx);
}

/// `%`, tab and line ends escaped: one field of a record line.
#[cfg_attr(not(any(windows, target_os = "linux", target_os = "macos")), allow(dead_code))]
pub(crate) fn clean(s: &str) -> String {
    s.replace('%', "%25").replace('\t', "%09").replace('\n', "%0A").replace('\r', "%0D")
}

#[cfg_attr(not(any(windows, target_os = "linux", target_os = "macos")), allow(dead_code))]
pub(crate) fn unclean(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let hex = |c: u8| match c {
            b'0'..=b'9' => Some(c - b'0'),
            b'A'..=b'F' => Some(c - b'A' + 10),
            _ => None,
        };
        if b[i] == b'%'
            && i + 2 < b.len()
            && let (Some(h), Some(l)) = (hex(b[i + 1]), hex(b[i + 2]))
        {
            out.push(h * 16 + l);
            i += 3;
            continue;
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// An alarm as its record holds it (the id is the file's name).
#[cfg_attr(not(any(windows, target_os = "linux", target_os = "macos")), allow(dead_code))]
pub(crate) fn serialize(a: &Alarm) -> String {
    let mut s = format!("at\t{}\ntask\t{}\npayload\t{}\ntitle\t{}\nbody\t{}\n", a.at_unix_ms, clean(&a.task), clean(&a.payload), clean(&a.title), clean(&a.body));
    for x in &a.actions {
        s += &format!("action\t{}\t{}\n", clean(&x.id), clean(&x.label));
    }
    s
}

#[cfg_attr(not(any(windows, target_os = "linux", target_os = "macos")), allow(dead_code))]
pub(crate) fn parse(text: &str) -> Option<Alarm> {
    let mut a = Alarm::default();
    for line in text.lines() {
        let Some((key, val)) = line.split_once('\t') else { continue };
        match key {
            "at" => a.at_unix_ms = val.parse().unwrap_or(0),
            "task" => a.task = unclean(val),
            "payload" => a.payload = unclean(val),
            "title" => a.title = unclean(val),
            "body" => a.body = unclean(val),
            "action" => {
                let (id, label) = val.split_once('\t').unwrap_or((val, ""));
                a.actions.push(Action { id: unclean(id), label: unclean(label) });
            }
            _ => {}
        }
    }
    (!a.task.is_empty()).then_some(a)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_record_reads_back() {
        let a = Alarm { id: 3, at_unix_ms: 1_800_000_000_000, title: "Alarm".into(), body: "07:00 \u{b7} Work\tx".into(), payload: "clock://ring/alarm/3?a=50%".into(), task: "clock.ring".into(), actions: vec![Action::new("snooze", "Snooze"), Action::new("dismiss", "Dis\nmiss")], ..Alarm::default() };
        let mut b = parse(&serialize(&a)).expect("a record");
        b.id = 3;
        assert_eq!(b, a);
        assert!(parse("at\t1\n").is_none() || parse("task\t\n").is_none());
    }
}
