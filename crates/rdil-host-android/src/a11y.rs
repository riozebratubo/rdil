//! TalkBack (DIL's dil_android.cpp, "Accessibility"): the runtime's accessibility tree
//! pushed to DilAccessView, an always-present overlay whose AccessibilityNodeProvider
//! virtualises it. Carried as dex beside the input method's bridge.
//!
//! Until a service runs (nativeSetActive) the tree is neither walked nor pushed: with
//! TalkBack off a frame costs one atomic load. A click comes on the UI thread as a node's
//! number; it is queued, and the next frame taps the node's centre as a finger would.

use crate::activity::{wake, with_activity};
use crate::ime::INPUT_DEX;
use crate::{loge, logi};
use rdil_sys::android::jni::{Arg, Env, Global, Native, NativeEnv, Val};
use rdil_sys::android::ndk::now_seconds;
use rdil_ui::a11y::{A11yTree, Role, adjust_item};
use rdil_ui::registry::AnyComponent;
use rdil_ui::{Ctx, Cx};
use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};

/// Whether any accessibility service is running.
static ACTIVE: AtomicBool = AtomicBool::new(false);
/// The next push sends the whole tree: a service that just started has seen none of it.
static RESEND: AtomicBool = AtomicBool::new(false);

/// What a service asked for, until the next frame.
#[derive(Clone, Copy, Debug)]
enum Ask {
    Click(i32),
    /// a slider stepped, +1 or -1
    Adjust(i32, i32),
}

static ASKED: Mutex<Vec<Ask>> = Mutex::new(Vec::new());

thread_local! {
    /// The tree last pushed: what a click's number looks up.
    static LAST: RefCell<A11yTree> = RefCell::new(A11yTree::default());
}

fn ask(a: Ask) {
    ASKED.lock().unwrap_or_else(|p| p.into_inner()).push(a);
    wake();
}

extern "system" fn native_click(_: NativeEnv, _: Arg, id: i32) {
    ask(Ask::Click(id));
}

extern "system" fn native_adjust(_: NativeEnv, _: Arg, id: i32, dir: i32) {
    ask(Ask::Adjust(id, dir));
}

/// A service started or stopped (its listener, and once from init()).
extern "system" fn native_set_active(_: NativeEnv, _: Arg, on: u8) {
    let on = on != 0;
    if ACTIVE.swap(on, Ordering::AcqRel) != on {
        logi(if on { "accessibility: a service is on, the tree is pushed" } else { "accessibility: no service, nothing walked" });
        RESEND.store(on, Ordering::Release);
        wake(); // the next frame pushes the tree
    }
}

const INIT: &std::ffi::CStr = c"(Landroid/app/Activity;)V";
const SET_TREE: &std::ffi::CStr = c"(Landroid/app/Activity;[I[Ljava/lang/String;[Ljava/lang/String;IILjava/lang/String;Ljava/lang/String;)V";

fn load(env: Env) -> Option<Global> {
    if INPUT_DEX.is_empty() {
        return None; // no JDK at build time
    }
    let Some(cls) = with_activity(|env, a| env.dex_class(&a.object, a.sdk, INPUT_DEX, "dil.DilAccessView", "dil_access.dex")).flatten() else {
        loge("accessibility bridge: no dil.DilAccessView in the dex");
        return None;
    };
    let natives = [
        Native::new(c"nativeClick", c"(I)V", native_click as extern "system" fn(_, _, _)),
        Native::new(c"nativeAdjust", c"(II)V", native_adjust as extern "system" fn(_, _, _, _)),
        Native::new(c"nativeSetActive", c"(Z)V", native_set_active as extern "system" fn(_, _, _)),
    ];
    if !env.loud().register(&cls, &natives) || !env.has_static(&cls, c"init", INIT) || !env.has_static(&cls, c"setTree", SET_TREE) {
        loge("accessibility bridge: DilAccessView is not the one this build knows");
        return None;
    }
    logi("accessibility bridge loaded");
    env.global(&cls)
}

fn class() -> Option<&'static Global> {
    static CLASS: OnceLock<Option<Global>> = OnceLock::new();
    CLASS.get_or_init(|| load(Env::here()?)).as_ref()
}

/// The overlay, added once an activity.
pub(crate) fn init() {
    if let Some(cls) = class() {
        with_activity(|env, a| env.loud().s_void(cls, c"init", INIT, &[Val::L(&a.object)]));
    }
}

fn pack(t: &A11yTree) -> Vec<i32> {
    let mut v = Vec::with_capacity(t.nodes.len() * 7);
    for n in &t.nodes {
        let flags = n.checkable as i32 | (n.checked as i32) << 1 | (n.enabled as i32) << 2 | (n.clickable as i32) << 3 | (n.adjustable as i32) << 4;
        let b = n.bounds;
        v.extend([n.parent.map_or(-1, |p| p as i32), role_number(n.role), flags, b.x as i32, b.y as i32, (b.x + b.w) as i32, (b.y + b.h) as i32]);
    }
    v
}

/// DilAccessView's numbers are the enum's.
fn role_number(r: Role) -> i32 {
    r as i32
}

/// After each built frame. True when the frame it asks for is the next one (a click to
/// press).
pub(crate) fn push(cx: &mut Cx, c: &Ctx, screen: &mut dyn AnyComponent) -> bool {
    let Some(cls) = class() else { return false };
    let on = ACTIVE.load(Ordering::Acquire);
    // names and descriptions are worked out only while a service reads them
    if on != cx.tree.names_wanted() {
        cx.tree.set_names_wanted(on);
        if on {
            cx.tree.want_next_frame();
        }
    }
    if !on {
        LAST.with(|l| *l.borrow_mut() = A11yTree::default());
        return false;
    }
    if RESEND.swap(false, Ordering::AcqRel) {
        LAST.with(|l| *l.borrow_mut() = A11yTree::default());
    }

    // What was asked since the last frame, against the tree as it stood then -- not this
    // frame's, which may already have moved or removed the node that was tapped.
    let root = screen.root();
    let layers = rdil_ui::popup::overlay::a11y_layers(cx, root);
    let asked = std::mem::take(&mut *ASKED.lock().unwrap_or_else(|p| p.into_inner()));
    let mut tapped = false;
    for a in asked {
        let id = match a {
            Ask::Click(id) | Ask::Adjust(id, _) => id,
        };
        let Some((item, b)) = LAST.with(|l| l.borrow().nodes.get(id as usize).map(|n| (n.item, n.bounds))) else { continue };
        match a {
            Ask::Click(_) => {
                // a pointer of its own, never a finger's
                const SYNTHETIC: i32 = 0x7fff_fff0;
                let (x, y, t) = (b.x + b.w * 0.5, b.y + b.h * 0.5, now_seconds());
                cx.tree.press(SYNTHETIC, x, y, t);
                cx.tree.release(SYNTHETIC, x, y, t);
                tapped = true;
            }
            Ask::Adjust(_, dir) => {
                screen.dispatch_with(cx, c, &mut |cx, d| {
                    adjust_item(cx, d, c, root, &layers, item, dir);
                });
                tapped = true;
            }
        }
    }

    // a popup, menu or drawer opening or closing: TalkBack's focus moves into it, or back
    // to what opened it, and the pane is said
    let (changed, change) = LAST.with(|l| l.borrow_mut().rebuild(&mut cx.tree, root, &layers));
    if !changed {
        return tapped;
    }
    LAST.with(|l| {
        let t = l.borrow();
        with_activity(|env, a| {
            let names: Vec<&str> = t.nodes.iter().map(|n| n.name.as_str()).collect();
            let descs: Vec<&str> = t.nodes.iter().map(|n| n.description.as_str()).collect();
            let (packed, names, descs) = (env.ints(&pack(&t))?, env.strings(&names)?, env.strings(&descs)?);
            let (pane, say) = (env.jstring(&change.pane)?, env.jstring(&change.announce)?);
            let focus = change.focus.map_or(-1, |f| f as i32);
            let what = if change.opened { 1 } else if change.closed { 2 } else { 0 };
            env.loud().s_void(cls, c"setTree", SET_TREE, &[Val::L(&a.object), Val::L(&packed), Val::L(&names), Val::L(&descs), Val::I(focus), Val::I(what), Val::L(&pane), Val::L(&say)]).then_some(())
        });
    });
    tapped
}
