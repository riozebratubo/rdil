//! rdil-notify on the Mac (DIL's dil_notify_apple.mm, D91): UNUserNotificationCenter, through
//! rdil-sys macos/usernotify.rs. There are no channels: create_channel() does nothing,
//! importance is the person's setting, and `ongoing` and `progress` have no counterpart. A
//! schedule repeats only when its interval is the repeat (the system repeats a time-interval
//! trigger at its own interval, no less than a minute); one with a first time of its own
//! fires once. Only an app in a bundle has a centre: elsewhere nothing is installed and the
//! front's fallback (the log and a drawn toast) answers.

use crate::{Backend, Channel, Notification, Tap};
use rdil_core::{PostHost, Poster};
use rdil_sys::macos::usernotify as un;
use rdil_ui::Cx;
use std::sync::Mutex;
use std::sync::atomic::{AtomicI32, Ordering};

#[link(name = "UserNotifications", kind = "framework")]
unsafe extern "C" {}

static NEXT_ID: AtomicI32 = AtomicI32::new(1000);
static POSTER: Mutex<Option<Poster<Cx>>> = Mutex::new(None);

fn post(f: impl FnOnce(&mut Cx) + Send + 'static) {
    if let Some(p) = POSTER.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
        p.post(f);
    }
}

/// A tap: the window shown (a launch for an alarm keeps it hidden until one), the tap
/// handed on.
fn tapped(id: i32, payload: String) {
    post(move |cx| {
        rdil_ui::app_window::show(cx);
        rdil_ui::screen::notify::deliver(cx, Tap { id, payload, source: "local".into() });
    });
}

/// A push's notification tapped: source "push", as on Android (D92 stage 4).
fn push_tapped(payload: String) {
    post(move |cx| {
        rdil_ui::app_window::show(cx);
        rdil_ui::screen::notify::deliver(cx, Tap { id: 0, payload, source: "push".into() });
    });
}

fn answered(_granted: bool) {
    post(rdil_ui::screen::platform::permissions_changed);
}

pub(crate) fn install(cx: &mut Cx) {
    if !un::available() {
        rdil_core::log::info("dil.notify", "not in an app bundle: notifications are logged and toasted");
        return;
    }
    *POSTER.lock().unwrap_or_else(|e| e.into_inner()) = Some(PostHost::posted(cx).poster());
    // before the app finishes launching, for the tap that launched it to arrive
    un::start_taps(tapped);
    un::set_push_tap_hook(Some(push_tapped));
    rdil_ui::screen::notify::set_backend(cx, Some(Box::new(Apple)));
}

fn allowed() -> bool {
    matches!(un::status(), 2..=4) // authorized, provisional, ephemeral
}

/// show() and schedule() post while the settings answer is still out: the centre itself
/// drops an unauthorized request, so one posted right at launch is not lost to the first
/// fetch. permitted() stays strict.
fn may_post() -> bool {
    un::status() < 0 || allowed()
}

fn id_of(n: &Notification) -> i32 {
    if n.id != 0 { n.id } else { NEXT_ID.fetch_add(1, Ordering::Relaxed) }
}

struct Apple;

impl Backend for Apple {
    fn create_channel(&mut self, _c: &Channel) {}

    fn show(&mut self, n: &Notification) -> i32 {
        if !may_post() {
            return 0;
        }
        let id = id_of(n);
        un::post(id, &n.title, &n.body, &n.payload, n.silent, 0.5, false);
        id
    }

    fn schedule(&mut self, n: &Notification, at_unix_ms: i64, repeat_ms: i64) -> i32 {
        if !may_post() {
            return 0;
        }
        let id = id_of(n);
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64() * 1000.0);
        let mut after = ((at_unix_ms as f64 - now) / 1000.0).max(1.0);
        let mut repeats = false;
        if repeat_ms >= 60000 && (after - repeat_ms as f64 / 1000.0).abs() < 1.5 {
            repeats = true;
            after = repeat_ms as f64 / 1000.0;
        }
        un::post(id, &n.title, &n.body, &n.payload, n.silent, after, repeats);
        id
    }

    fn cancel(&mut self, id: i32) {
        un::remove(id);
    }

    fn cancel_all(&mut self) {
        un::remove_all();
    }

    fn permitted(&self) -> bool {
        un::refresh_status();
        allowed()
    }

    fn request_permission(&mut self) -> Option<&'static str> {
        un::request_authorization(answered);
        None
    }

    fn can_schedule_exact(&self) -> bool {
        true
    }

    fn open_exact_alarm_settings(&mut self) {}
}
