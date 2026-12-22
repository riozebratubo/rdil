//! Links and shares other apps send (DIL's dil_inbound_android.cpp): the trampoline
//! activity dil.DilInbound (java/apk/dil/DilInbound.java, in classes.dex with the app's
//! `links` or `share_in` feature) queues what it was sent; this drains the queue when the
//! app starts and each time it comes back to the front, and hands each record to
//! rdil_ui::inbound as the desktop hosts do.

use crate::activity::{app_class, with_activity};
use crate::app::add_resume_hook;
use rdil_sys::android::jni::Val;
use rdil_ui::Cx;
use rdil_ui::inbound::{Shared, deliver_link, deliver_shared};
use std::cell::Cell;

/// The records not yet taken, as DilInbound.take() flattens them.
fn take() -> Vec<String> {
    with_activity(|env, a| {
        let Some(cls) = app_class(env, "dil.DilInbound") else { return Vec::new() };
        let Some(arr) = env.s_obj(&*cls, c"take", c"(Landroid/content/Context;)[Ljava/lang/String;", &[Val::L(&a.object)]) else { return Vec::new() };
        (0..env.array_len(&arr)).filter_map(|i| env.element(&arr, i)).map(|s| env.text(&s)).collect()
    })
    .unwrap_or_default()
}

// Records: a length, then that many fields.
//   "L", url
//   "S", text, subject, then path, MIME type per file
fn drain(at_launch: bool) {
    let f = take();
    let mut i = 0;
    while i < f.len() {
        let n = f[i].parse::<usize>().unwrap_or(0);
        i += 1;
        if n == 0 || i + n > f.len() {
            break;
        }
        match f[i].as_str() {
            "L" if n >= 2 => deliver_link(&f[i + 1], at_launch),
            "S" if n >= 3 => {
                let mut s = Shared { text: f[i + 1].clone(), subject: f[i + 2].clone(), ..Shared::default() };
                let mut k = 3;
                while k + 1 < n {
                    s.files.push(f[i + k].clone());
                    s.mime_types.push(f[i + k + 1].clone());
                    k += 2;
                }
                deliver_shared(s);
            }
            _ => {}
        }
        i += n;
    }
}

thread_local! {
    static LAUNCHED: Cell<bool> = const { Cell::new(false) };
}

fn on_resume(_cx: &mut Cx) {
    // the first resume is the start: what started the app
    let at_launch = !LAUNCHED.replace(true);
    drain(at_launch);
}

/// What the app's glue calls as it starts, with `links` or `share_in` on (DIL's
/// inbound_host_start): the queue is drained at once and on every return to the front.
pub fn start(_cx: &mut Cx) {
    LAUNCHED.set(true);
    drain(true);
    add_resume_hook(on_resume);
}
