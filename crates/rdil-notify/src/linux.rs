//! rdil-notify on Linux (DIL's dil_notify_linux.cpp): org.freedesktop.Notifications, on a
//! session-bus connection of its own and a thread that answers it, as the tray does.
//!
//! - show(): Notify, its "default" action the tap. A tap or a button is heard as
//!   ActionInvoked while this process runs; one left on screen by a process that ended
//!   goes nowhere (the specification has no way back to a program that is gone).
//! - schedule(): a record in <files>/dil_notify/<id>.txt and a systemd user timer
//!   (rdil-dbus's systemd.rs) that starts the program with `--dil-notify-due <id>`. That
//!   launch hands it to the instance running, which shows it; with none, it is the app,
//!   its window hidden, showing the notification and staying for its tap, quitting when
//!   it is closed.
//! - The instance: this connection owns `<app id>.DilInstance` and answers Due(i), Fire(i)
//!   (rdil-alarm's) on /org/dil/Instance; a launch asks that name first.

use rdil_core::post::Poster;
use rdil_dbus::systemd::{self, Start};
use rdil_dbus::{Connection, Kind, Message, NAME_DO_NOT_QUEUE, NAME_PRIMARY_OWNER, NO_REPLY_EXPECTED, Value};
use rdil_sys::linux::sys::{WakeFd, wait};
use rdil_ui::Cx;
use rdil_ui::screen::notify::{Channel, Notification, Tap};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

const NOTIFICATIONS: &str = "org.freedesktop.Notifications";
const NOTIFICATIONS_PATH: &str = "/org/freedesktop/Notifications";
const INSTANCE_PATH: &str = "/org/dil/Instance";
const INSTANCE: &str = "org.dil.Instance";

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

fn app_id() -> String {
    let id = rdil_sys::identity::app_id();
    if id.is_empty() { "app".into() } else { id }
}

/// The well-known name the running instance owns.
pub fn instance_name() -> String {
    // a bus name's elements may not start with a digit, nor hold '-'
    let id: String = app_id().split('.').map(|e| {
        let e: String = e.chars().map(|c| if c.is_ascii_alphanumeric() || c == '_' { c } else { '_' }).collect();
        if e.starts_with(|c: char| c.is_ascii_digit()) || e.is_empty() { format!("_{e}") } else { e }
    }).collect::<Vec<_>>().join(".");
    format!("{id}.DilInstance")
}

/// What one notification is, on the way out.
#[derive(Clone, Debug)]
pub struct Out {
    /// ours (the app's or the alarm's id)
    pub id: i32,
    /// "alarm" for rdil-alarm's (a button is its action), "" a plain one
    pub kind: &'static str,
    pub title: String,
    pub body: String,
    pub payload: String,
    /// (id, label) buttons beside the tap
    pub actions: Vec<(String, String)>,
    /// 0 low, 1 normal, 2 critical
    pub urgency: u8,
    pub silent: bool,
    /// stays until acted on
    pub resident: bool,
    /// 0..100, or None
    pub value: Option<i32>,
}

enum Ask {
    Show(Out),
    Close(&'static str, i32),
    CloseAll,
}

/// What the person or another launch did.
enum Heard {
    Tap(i32, String),
    Act(i32, String, String),
    Closed(i32),
    Due(i32),
    Fire(i32),
}

struct Link {
    asks: Mutex<Vec<Ask>>,
    heard: Mutex<Vec<Heard>>,
    wake: WakeFd,
    /// the server answered GetServerInformation
    server: AtomicBool,
}

static LINK: OnceLock<Option<Arc<Link>>> = OnceLock::new();
static POSTER: Mutex<Option<Poster<Cx>>> = Mutex::new(None);
static FILES: Mutex<String> = Mutex::new(String::new());

type ActHook = fn(&mut Cx, i32, &str, &str);
type IdHook = fn(&mut Cx, i32);
static ACT_HOOK: Mutex<Option<ActHook>> = Mutex::new(None);
static FIRE_HOOK: Mutex<Option<IdHook>> = Mutex::new(None);
static CLOSED_HOOK: Mutex<Option<IdHook>> = Mutex::new(None);

/// What a button on rdil-alarm's notification runs (its Acted).
pub fn set_act_hook(h: Option<ActHook>) {
    *lock(&ACT_HOOK) = h;
}

/// What another launch's Fire(id) runs here (rdil-alarm's ring).
pub fn set_fire_hook(h: Option<IdHook>) {
    *lock(&FIRE_HOOK) = h;
}

/// A notification of this process's was closed (dismissed, expired, taken down).
pub fn set_closed_hook(h: Option<IdHook>) {
    *lock(&CLOSED_HOOK) = h;
}

fn link() -> Option<&'static Arc<Link>> {
    LINK.get_or_init(|| start(Connection::session().ok()?)).as_ref()
}

fn start(mut bus: Connection) -> Option<Arc<Link>> {
    let link = Arc::new(Link { asks: Mutex::default(), heard: Mutex::default(), wake: WakeFd::new()?, server: AtomicBool::new(false) });
    let info = bus.call(Message::call(NOTIFICATIONS, NOTIFICATIONS_PATH, NOTIFICATIONS, "GetServerInformation", Vec::new()), 2000);
    link.server.store(info.is_ok_and(|r| !r.is_error()), Ordering::Release);
    for member in ["ActionInvoked", "NotificationClosed"] {
        bus.add_match(&format!("type='signal',interface='{NOTIFICATIONS}',member='{member}'"));
    }
    if bus.request_name(&instance_name(), NAME_DO_NOT_QUEUE) != NAME_PRIMARY_OWNER {
        rdil_core::log::info("dil.notify", &format!("{} is another's: a launch hands nothing to this one", instance_name()));
    }
    let l = link.clone();
    std::thread::Builder::new().name("rdil-notify".into()).spawn(move || Thread::new(bus, l).run()).ok()?;
    Some(link)
}

fn ask(a: Ask) -> bool {
    let Some(l) = link() else { return false };
    lock(&l.asks).push(a);
    l.wake.wake();
    true
}

/// Shows `o`; false with no session bus.
pub fn show_out(o: Out) -> bool {
    ask(Ask::Show(o))
}

/// Takes one of the app's down.
pub fn close(id: i32) {
    close_kind("", id);
}

/// Takes one of `kind`'s down ("alarm": rdil-alarm's).
pub fn close_kind(kind: &'static str, id: i32) {
    if LINK.get().is_some() {
        ask(Ask::Close(kind, id));
    }
}

/// Whether a notification server answers.
pub fn available() -> bool {
    link().is_some_and(|l| l.server.load(Ordering::Acquire))
}

/// Asks the instance running (another process) to do `member`(id): true when one did.
pub fn hand_to_instance(member: &str, id: i32) -> bool {
    let Ok(mut bus) = Connection::session() else { return false };
    bus.call(Message::call(&instance_name(), INSTANCE_PATH, INSTANCE, member, vec![Value::I32(id)]), 5000).is_ok_and(|r| !r.is_error())
}

// ---- the thread ----

struct Shown {
    server_id: u32,
    kind: &'static str,
    payload: String,
}

struct Thread {
    bus: Connection,
    link: Arc<Link>,
    /// by (kind, our id): an alarm and a notification may share a number
    shown: BTreeMap<(&'static str, i32), Shown>,
    /// the Notify calls on their way, by serial
    pending: BTreeMap<u32, (&'static str, i32)>,
}

impl Thread {
    fn new(bus: Connection, link: Arc<Link>) -> Thread {
        Thread { bus, link, shown: BTreeMap::new(), pending: BTreeMap::new() }
    }

    fn tell(&self, h: Heard) {
        lock(&self.link.heard).push(h);
        if let Some(p) = &*lock(&POSTER) {
            p.post(deliver);
        }
    }

    fn run(mut self) {
        let mut ready = Vec::new();
        while self.bus.connected() {
            if !self.bus.has_queued() {
                wait(&[self.bus.fd(), self.link.wake.fd()], None, &mut ready);
            }
            self.link.wake.drain();
            let asks = std::mem::take(&mut *lock(&self.link.asks));
            for a in asks {
                self.asked(a);
            }
            for m in self.bus.dispatch() {
                self.heard(&m);
            }
        }
    }

    fn asked(&mut self, a: Ask) {
        let close = |bus: &mut Connection, server_id: u32| {
            let mut m = Message::call(NOTIFICATIONS, NOTIFICATIONS_PATH, NOTIFICATIONS, "CloseNotification", vec![Value::U32(server_id)]);
            m.flags = NO_REPLY_EXPECTED;
            bus.send(m);
        };
        match a {
            Ask::Show(o) => {
                let replaces = self.shown.get(&(o.kind, o.id)).map_or(0, |s| s.server_id);
                let mut actions = vec!["default".to_string(), "Open".to_string()];
                for (id, label) in &o.actions {
                    actions.extend([id.clone(), label.clone()]);
                }
                let mut hints = vec![("urgency", Value::Byte(o.urgency.min(2))), ("desktop-entry", Value::Str(app_id()))];
                if o.silent {
                    hints.push(("suppress-sound", Value::Bool(true)));
                }
                if o.resident {
                    hints.push(("resident", Value::Bool(true)));
                }
                if let Some(v) = o.value {
                    hints.push(("value", Value::I32(v.clamp(0, 100))));
                }
                let timeout = if o.resident || o.urgency >= 2 { 0 } else { -1 };
                let args = vec![Value::Str(app_id()), Value::U32(replaces), Value::Str(app_id()), Value::Str(o.title), Value::Str(o.body), Value::strings(&actions), Value::dict(hints), Value::I32(timeout)];
                let serial = self.bus.send(Message::call(NOTIFICATIONS, NOTIFICATIONS_PATH, NOTIFICATIONS, "Notify", args));
                if serial != 0 {
                    self.pending.insert(serial, (o.kind, o.id));
                    self.shown.insert((o.kind, o.id), Shown { server_id: replaces, kind: o.kind, payload: o.payload });
                }
            }
            Ask::Close(kind, id) => {
                if let Some(s) = self.shown.remove(&(kind, id)).filter(|s| s.server_id != 0) {
                    close(&mut self.bus, s.server_id);
                }
            }
            Ask::CloseAll => {
                for s in std::mem::take(&mut self.shown).into_values().filter(|s| s.server_id != 0) {
                    close(&mut self.bus, s.server_id);
                }
            }
        }
    }

    fn ours(&self, server_id: u32) -> Option<((&'static str, i32), &Shown)> {
        self.shown.iter().find(|s| s.1.server_id == server_id && server_id != 0).map(|(k, s)| (*k, s))
    }

    fn heard(&mut self, m: &Message) {
        match m.kind {
            Kind::Return => {
                if let (Some(key), Some(server_id)) = (self.pending.remove(&m.reply_serial), m.body.first().and_then(Value::uint))
                    && let Some(s) = self.shown.get_mut(&key)
                {
                    s.server_id = server_id as u32;
                }
            }
            Kind::Error => {
                self.pending.remove(&m.reply_serial);
            }
            Kind::Signal if m.interface == NOTIFICATIONS && m.member == "ActionInvoked" => {
                let (Some(server_id), Some(action)) = (m.body.first().and_then(Value::uint), m.body.get(1).and_then(Value::str)) else { return };
                let Some(((_, id), s)) = self.ours(server_id as u32) else { return };
                let h = match (s.kind, action) {
                    ("alarm", a) if a != "default" => Heard::Act(id, a.to_string(), s.payload.clone()),
                    _ => Heard::Tap(id, s.payload.clone()),
                };
                self.tell(h);
            }
            Kind::Signal if m.interface == NOTIFICATIONS && m.member == "NotificationClosed" => {
                let Some(server_id) = m.body.first().and_then(Value::uint) else { return };
                if let Some((key, _)) = self.ours(server_id as u32) {
                    self.shown.remove(&key);
                    if key.0.is_empty() {
                        self.tell(Heard::Closed(key.1));
                    }
                }
            }
            Kind::Call => {
                let id = m.body.first().and_then(Value::sint).map(|v| v as i32);
                let reply = match (m.path.as_str(), m.interface.as_str(), m.member.as_str(), id) {
                    (INSTANCE_PATH, INSTANCE, "Due", Some(id)) => {
                        self.tell(Heard::Due(id));
                        Message::reply_to(m, Vec::new())
                    }
                    (INSTANCE_PATH, INSTANCE, "Fire", Some(id)) => {
                        self.tell(Heard::Fire(id));
                        Message::reply_to(m, Vec::new())
                    }
                    _ => Message::error_to(m, "org.freedesktop.DBus.Error.UnknownMethod", &m.member),
                };
                if m.flags & NO_REPLY_EXPECTED == 0 {
                    self.bus.send(reply);
                }
            }
            _ => {}
        }
    }
}

/// On the frame thread: what was heard.
fn deliver(cx: &mut Cx) {
    let Some(Some(l)) = LINK.get() else { return };
    let heard = std::mem::take(&mut *lock(&l.heard));
    for h in heard {
        match h {
            Heard::Tap(id, payload) => {
                rdil_core::log::info("dil.notify", &format!("notification {id} tapped"));
                rdil_ui::app_window::show(cx);
                rdil_ui::screen::notify::deliver(cx, Tap { id, payload, source: "local".into() });
            }
            Heard::Act(id, action, payload) => {
                if let Some(h) = *lock(&ACT_HOOK) {
                    h(cx, id, &action, &payload);
                }
            }
            Heard::Closed(id) => {
                if let Some(h) = *lock(&CLOSED_HOOK) {
                    h(cx, id);
                }
                quit_when_left(cx, id);
            }
            Heard::Due(id) => show_due(id),
            Heard::Fire(id) => {
                if let Some(h) = *lock(&FIRE_HOOK) {
                    h(cx, id);
                }
            }
        }
    }
}

// ---- scheduled ones ----

fn records_dir() -> String {
    format!("{}/dil_notify", lock(&FILES))
}

fn record_path(id: i32) -> String {
    format!("{}/{id}.txt", records_dir())
}

fn tag_of(id: i32) -> String {
    format!("notify {id}")
}

/// "title\nbody\npayload\nrepeat_ms\nsilent", each line's newlines escaped.
fn record_of(n: &Notification, repeat_ms: i64) -> String {
    let line = |s: &str| s.replace('\\', "\\\\").replace('\n', "\\n");
    format!("{}\n{}\n{}\n{repeat_ms}\n{}\n", line(&n.title), line(&n.body), line(&n.payload), u8::from(n.silent))
}

fn notification_of(id: i32, text: &str) -> Option<(Notification, i64)> {
    let unline = |s: &str| {
        let mut out = String::new();
        let mut it = s.chars();
        while let Some(c) = it.next() {
            match (c, if c == '\\' { it.next() } else { None }) {
                ('\\', Some('n')) => out.push('\n'),
                ('\\', Some(o)) => out.push(o),
                (c, _) => out.push(c),
            }
        }
        out
    };
    let mut l = text.split('\n');
    let (title, body, payload) = (unline(l.next()?), unline(l.next()?), unline(l.next()?));
    let repeat = l.next()?.parse().ok()?;
    let silent = l.next() == Some("1");
    Some((Notification { id, title, body, payload, silent, ..Notification::default() }, repeat))
}

fn out_of(n: &Notification) -> Out {
    let value = (n.progress >= 0).then(|| n.progress * 100 / n.progress_max.max(1));
    Out { id: n.id, kind: "", title: n.title.clone(), body: n.body.clone(), payload: n.payload.clone(), actions: Vec::new(), urgency: 1, silent: n.silent || value.is_some() || n.progress == -2, resident: n.ongoing, value }
}

/// A scheduled one came due here: shown, and its record let go when it does not repeat.
fn show_due(id: i32) {
    let Some((n, repeat)) = std::fs::read_to_string(record_path(id)).ok().and_then(|t| notification_of(id, &t)) else {
        rdil_core::log::info("dil.notify", &format!("scheduled {id}: no record (cancelled meanwhile)"));
        return;
    };
    show_out(out_of(&n));
    if repeat <= 0 {
        let _ = std::fs::remove_file(record_path(id));
        systemd::remove(&app_id(), &tag_of(id));
    }
}

/// The ids a launch for a scheduled one is staying for: when the last is closed, a launch
/// whose window was never shown ends.
static STAYING: Mutex<Vec<i32>> = Mutex::new(Vec::new());

fn quit_when_left(cx: &mut Cx, id: i32) {
    let empty = {
        let mut s = lock(&STAYING);
        let had = s.contains(&id);
        s.retain(|&x| x != id);
        had && s.is_empty()
    };
    if empty && rdil_ui::app_window::start_hidden(cx) && !rdil_ui::app_window::shown(cx) {
        rdil_ui::app_window::quit(cx);
    }
}

// ---- the backend ----

struct Linux {
    next_id: i32,
}

impl Linux {
    /// DIL's --g_next_id: one below the last.
    fn fresh_id(&mut self) -> i32 {
        self.next_id -= 1;
        self.next_id
    }
}

fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
}

impl rdil_ui::screen::notify::Backend for Linux {
    fn create_channel(&mut self, _c: &Channel) {} // Linux has none

    fn show(&mut self, n: &Notification) -> i32 {
        let id = if n.id != 0 { n.id } else { self.fresh_id() };
        if !available() {
            return 0;
        }
        show_out(Out { id, ..out_of(n) });
        id
    }

    fn schedule(&mut self, n: &Notification, at_unix_ms: i64, repeat_ms: i64) -> i32 {
        let id = if n.id != 0 { n.id } else { self.fresh_id() };
        let _ = std::fs::create_dir_all(records_dir());
        if std::fs::write(record_path(id), record_of(n, repeat_ms.max(0))).is_err() {
            return 0;
        }
        let repeat = if repeat_ms > 0 { repeat_ms.max(60_000) } else { 0 };
        let s = Start { tag: tag_of(id), argv: vec![systemd::program(), "--dil-notify-due".into(), id.to_string()], at_unix_ms: at_unix_ms.max(now_ms()), period_ms: repeat, on_mains: false, persisted: true, description: format!("dil::notify {id} of {}", app_id()) };
        match systemd::set(&app_id(), &s) {
            Ok(()) => id,
            Err(e) => {
                rdil_core::log::error("dil.notify", &format!("schedule {id}: {e}"));
                let _ = std::fs::remove_file(record_path(id));
                0
            }
        }
    }

    fn cancel(&mut self, id: i32) {
        close(id);
        systemd::remove(&app_id(), &tag_of(id));
        let _ = std::fs::remove_file(record_path(id));
    }

    fn cancel_all(&mut self) {
        if LINK.get().is_some() {
            ask(Ask::CloseAll);
        }
        let ids: Vec<i32> = std::fs::read_dir(records_dir()).map(|d| d.flatten().filter_map(|e| e.path().file_stem()?.to_str()?.parse().ok()).collect()).unwrap_or_default();
        for id in ids {
            self.cancel(id);
        }
    }

    fn permitted(&self) -> bool {
        available()
    }

    fn request_permission(&mut self) -> Option<&'static str> {
        None
    }

    fn can_schedule_exact(&self) -> bool {
        true
    }

    fn open_exact_alarm_settings(&mut self) {}
}

pub(crate) fn install(cx: &mut Cx) {
    *lock(&FILES) = rdil_ui::screen::platform::files_dir(cx).to_string();
    *lock(&POSTER) = Some(rdil_core::PostHost::posted(cx).poster());
    rdil_ui::screen::notify::set_backend(cx, Some(Box::new(Linux { next_id: 0x7ff0_0000 })));
    let args: Vec<String> = std::env::args().collect();
    let Some(id) = args.iter().position(|a| a == "--dil-notify-due").and_then(|i| args.get(i + 1)).and_then(|v| v.parse::<i32>().ok()) else {
        // the instance: owns its name from the start, so a launch finds it -- but not a
        // launch for an alarm, which asks that name first (rdil-alarm's install)
        if !args.iter().any(|a| a == "--dil-alarm") {
            let _ = link();
        }
        return;
    };
    // a timer's launch: the instance running shows it; with none, this one does, with no
    // window until a tap asks for one, and goes when the notification does
    if hand_to_instance("Due", id) {
        std::process::exit(0);
    }
    let _ = link();
    lock(&STAYING).push(id);
    rdil_ui::app_window::set_start_hidden(cx, true);
    show_due(id);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn records_and_names() {
        let n = Notification { title: "Tea\\time".into(), body: "two\nlines".into(), payload: "open:x".into(), silent: true, ..Notification::default() };
        let (back, repeat) = notification_of(7, &record_of(&n, 60_000)).expect("read back");
        assert_eq!((back.title.as_str(), back.body.as_str(), back.payload.as_str(), back.silent, back.id, repeat), ("Tea\\time", "two\nlines", "open:x", true, 7, 60_000));
        rdil_sys::identity::set_app_id("org.dil.7up-app");
        assert_eq!(instance_name(), "org.dil._7up_app.DilInstance");
    }
}
