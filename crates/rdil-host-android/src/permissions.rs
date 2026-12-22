//! Runtime permissions (DIL's dil_android.cpp, has_permission() to request_permissions()).
//!
//! NativeActivity never hears onRequestPermissionsResult, so the answer is read back once
//! the dialog has gone: the dialog is an activity of its own, so ours pauses under it and
//! resumes after it, and the lifecycle sees both. A request the system answers without
//! showing anything ("don't ask again") pauses nothing, so one that has not paused the app
//! within a couple of seconds is read back then. One request is in flight at a time.

use crate::activity::{wake, with_activity};
use crate::loge;
use rdil_core::timer::{TimerHandle, after};
use rdil_core::TimerHost;
use rdil_sys::android::glue::{self, Activity};
use rdil_sys::android::jni::{Env, Val};
use rdil_ui::Cx;
use rdil_ui::screen::platform;
use std::cell::RefCell;
use std::collections::VecDeque;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

type Done = Box<dyn FnOnce(&mut Cx, bool)>;

struct Request {
    names: Vec<String>,
    done: Option<Done>,
}

/// The frame thread's. The front of the queue is the one in flight while `in_flight`.
#[derive(Default)]
struct State {
    queue: VecDeque<Request>,
    in_flight: bool,
    /// the app left the foreground after the request was sent
    paused: bool,
    serial: u64,
    timer: Option<TimerHandle>,
    /// asked for from inside a frame, through the platform host, which has no Cx in hand
    asked: Vec<Vec<String>>,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
}

/// Handed from the frame thread to the main thread, which really asks.
static TO_SEND: Mutex<Vec<String>> = Mutex::new(Vec::new());
/// the main thread has called requestPermissions
static SENT: AtomicBool = AtomicBool::new(false);

/// Arbitrary: NativeActivity ignores the code, as it ignores the result.
const REQUEST_CODE: i32 = 0x0d11;
/// How long a sent request may leave the app in the foreground before it is taken as
/// answered without a dialog.
const NO_DIALOG_MS: f64 = 2500.0;

/// checkSelfPermission() on the activity: whether "android.permission.X" is granted.
pub fn has_permission(name: &str) -> bool {
    with_activity(|env, a| {
        let n = env.jstring(name)?;
        env.int(&a.object, c"checkSelfPermission", c"(Ljava/lang/String;)I", &[Val::L(&n)])
    })
    .flatten()
        == Some(0)
}

fn all_granted(names: &[String]) -> bool {
    names.iter().all(|n| has_permission(n))
}

/// Asks for permissions -- the system's dialog, when any is not granted yet -- and calls
/// `done` on the frame thread with whether every one of them is granted now. Already
/// granted: `done` runs on the next frame, with no dialog.
pub fn request_permissions(cx: &mut Cx, names: &[String], done: impl FnOnce(&mut Cx, bool) + 'static) {
    STATE.with(|s| s.borrow_mut().queue.push_back(Request { names: names.to_vec(), done: Some(Box::new(done)) }));
    start_next(cx);
}

/// `Platform.requestPermission()`: taken up once the frame that asked is over.
pub(crate) fn ask(names: &[String]) {
    STATE.with(|s| s.borrow_mut().asked.push(names.to_vec()));
}

/// After a frame: what it asked for.
pub(crate) fn take_asked(cx: &mut Cx) {
    let asked = STATE.with(|s| std::mem::take(&mut s.borrow_mut().asked));
    for names in asked {
        STATE.with(|s| s.borrow_mut().queue.push_back(Request { names, done: None }));
        start_next(cx);
    }
}

fn start_next(cx: &mut Cx) {
    loop {
        let names = STATE.with(|s| {
            let s = s.borrow();
            if s.in_flight { None } else { s.queue.front().map(|r| r.names.clone()) }
        });
        let Some(names) = names else { return };
        if all_granted(&names) {
            // nothing to ask: the answer on the next frame rather than inside the caller
            let r = STATE.with(|s| s.borrow_mut().queue.pop_front());
            if let Some(mut done) = r.map(|r| r.done) {
                after(cx, 0.0, move |cx| {
                    if let Some(d) = done.take() {
                        d(cx, true);
                    }
                });
            }
            continue;
        }
        let serial = STATE.with(|s| {
            let mut s = s.borrow_mut();
            s.in_flight = true;
            s.paused = false;
            s.serial += 1;
            s.serial
        });
        SENT.store(false, Ordering::Release);
        *TO_SEND.lock().unwrap_or_else(|p| p.into_inner()) = names;
        glue::post_ui();
        arm_timer(cx, serial);
    }
}

/// Armed again while the main thread has not sent the request yet: that waits for the
/// activity's first resume, and the dialog cannot have been refused before it was shown.
fn arm_timer(cx: &mut Cx, serial: u64) {
    let h = after(cx, NO_DIALOG_MS, move |cx| {
        let stale = STATE.with(|s| {
            let s = s.borrow();
            !s.in_flight || s.serial != serial || s.paused
        });
        if stale {
            return;
        }
        if SENT.load(Ordering::Acquire) { finish(cx) } else { arm_timer(cx, serial) }
    });
    STATE.with(|s| s.borrow_mut().timer = Some(h));
}

fn finish(cx: &mut Cx) {
    let (r, timer) = STATE.with(|s| {
        let mut s = s.borrow_mut();
        s.in_flight = false;
        (s.queue.pop_front(), s.timer.take())
    });
    if let Some(t) = timer {
        cx.timers().cancel(t);
    }
    let Some(r) = r else { return };
    let ok = all_granted(&r.names);
    platform::permissions_changed(cx);
    wake();
    if let Some(done) = r.done {
        done(cx, ok);
    }
    start_next(cx);
}

/// On the main thread: Activity.requestPermissions(), which starts the system's dialog.
pub(crate) fn send_pending(env: Env, a: &Activity) {
    let names = std::mem::take(&mut *TO_SEND.lock().unwrap_or_else(|p| p.into_inner()));
    if names.is_empty() {
        return;
    }
    let sent = env.strings(&names).is_some_and(|n| env.loud().void(&a.object, c"requestPermissions", c"([Ljava/lang/String;I)V", &[Val::L(&n), Val::I(REQUEST_CODE)]));
    if !sent {
        loge("requestPermissions failed");
    }
    SENT.store(true, Ordering::Release);
}

/// From the lifecycle. Coming back to the foreground reads again every permission a binding
/// reads -- Settings may have changed one -- and answers the request in flight once its
/// dialog has come and gone.
pub(crate) fn on_lifecycle(cx: &mut Cx, active: bool, became_active: bool) {
    let answered = STATE.with(|s| {
        let mut s = s.borrow_mut();
        if !active && s.in_flight && SENT.load(Ordering::Acquire) {
            s.paused = true;
        }
        became_active && s.in_flight && s.paused
    });
    if became_active {
        platform::permissions_changed(cx);
        if answered {
            finish(cx);
        }
    }
}
