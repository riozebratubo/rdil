//! The input method bridge (DIL's dil_android.cpp, "The input method bridge"): DilInputView,
//! DIL's one-pixel View that gives an input method something to connect to, carried in
//! this library as dex. It is loaded the first time an editor takes active focus, or the
//! first time the bars change, and then shown, hidden and kept in step with that editor.
//! Java calls in on the UI thread with what the input method did; that waits under a lock
//! for the next frame.
//!
//! The same view reports the decor view's insets, and takes an Automatic drag out of the
//! app.

use crate::activity::{self, with_activity};
use crate::{loge, logi};
use rdil_core::frame::FrameHost;
use rdil_sys::android::jni::{Arg, Env, Global, Native, NativeEnv, Val};
use rdil_ui::drop::DragOut;
use rdil_ui::item::Tree;
use rdil_ui::registry::AnyComponent;
use rdil_ui::textinput::{self, EchoMode, ImeNotice, ImeState};
use rdil_ui::{Ctx, Cx, ItemId, Vec2};
use std::cell::Cell;
use std::ffi::CStr;
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::{Mutex, OnceLock};

/// The shared dex (every class of java/embedded), empty in a build with no JDK.
pub(crate) static INPUT_DEX: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/input.dex"));

struct Bridge {
    class: Global,
    /// not the input method's, and optional: an editor works without them
    watch_insets: bool,
    start_drag: bool,
}

const SHOW: &CStr = c"(Landroid/app/Activity;IIILjava/lang/String;II)V";
const SET_STATE: &CStr = c"(Landroid/app/Activity;Ljava/lang/String;IIZ)V";
const WATCH_INSETS: &CStr = c"(Landroid/app/Activity;)V";
const START_DRAG: &CStr = c"(Landroid/app/Activity;[Ljava/lang/String;[Ljava/lang/String;[Ljava/lang/String;)V";

/// Tried once a process: None where there is no dex, or it would not load.
static BRIDGE: OnceLock<Option<Bridge>> = OnceLock::new();

/// What the input method last said: the whole new state.
struct Said {
    text: String,
    sel: (i32, i32),
    compose: (i32, i32),
}

/// Written on the UI thread, read on the frame thread.
#[derive(Default)]
struct Inbox {
    said: Option<Said>,
    actions: usize,
}

static INBOX: Mutex<Inbox> = Mutex::new(Inbox { said: None, actions: 0 });
/// Moved by every show and handed to the view: what the input method says under another
/// number is an earlier editor's, and dropped. Changed only under INBOX's lock.
static SESSION: AtomicI32 = AtomicI32::new(0);

fn inbox() -> std::sync::MutexGuard<'static, Inbox> {
    INBOX.lock().unwrap_or_else(|p| p.into_inner())
}

thread_local! {
    /// the editor the input method serves
    static TARGET: Cell<Option<ItemId>> = const { Cell::new(None) };
}

pub(crate) fn forget_target() {
    TARGET.with(|t| t.set(None));
}

// ---- what Java calls, on the UI thread -----------------------------------------------------

/// Java's UTF-16 positions, as positions among the code points of the same text.
fn code_points(units: &[u16], at: i32) -> i32 {
    if at < 0 {
        return -1;
    }
    let n = (at as usize).min(units.len());
    // one a unit, but the second of a surrogate pair is its first's
    let paired = |i: usize| i > 0 && (0xDC00..0xE000).contains(&units[i]) && (0xD800..0xDC00).contains(&units[i - 1]);
    let inside = n < units.len() && paired(n);
    (0..n).filter(|&i| !paired(i)).count() as i32 - inside as i32
}

extern "system" fn native_state(e: NativeEnv, _: Arg, session: i32, text: Arg, ss: i32, se: i32, cs: i32, ce: i32) {
    if session != SESSION.load(Ordering::Acquire) {
        return; // an earlier editor's connection winding down after the next was shown
    }
    let u = e.env().utf16(&text);
    let at = |p| code_points(&u, p);
    let said = Said { text: String::from_utf16_lossy(&u), sel: (at(ss), at(se)), compose: (at(cs), at(ce)) };
    let mut b = inbox();
    // again, under the lock: a show while the text was being read made a new session
    if session == SESSION.load(Ordering::Acquire) {
        b.said = Some(said);
        drop(b);
        activity::wake(); // the editor takes it in the next frame
    }
}

extern "system" fn native_action(_: NativeEnv, _: Arg, session: i32, _action: i32) {
    let mut b = inbox();
    if session == SESSION.load(Ordering::Acquire) {
        b.actions += 1;
        drop(b);
        activity::wake();
    }
}

/// The keyboard's height, as the view measured it.
extern "system" fn native_keyboard(_: NativeEnv, _: Arg, px: i32) {
    crate::config::set_keyboard(px);
}

extern "system" fn native_insets(_: NativeEnv, _: Arg) {
    activity::insets_changed();
}

/// An Automatic drag of ours, as the view's OnDragListener reports it: 1 over (x, y), 2
/// gone off, 3 let go at (x, y), 4 ended.
static DRAG_REPORTS: Mutex<Vec<(i32, f32, f32, bool)>> = Mutex::new(Vec::new());

extern "system" fn native_drag(_: NativeEnv, _: Arg, what: i32, x: f32, y: f32, result: u8) {
    DRAG_REPORTS.lock().unwrap_or_else(|p| p.into_inner()).push((what, x, y, result != 0));
    activity::wake();
}

fn load(env: Env) -> Option<Bridge> {
    if INPUT_DEX.is_empty() {
        logi("input method bridge: not built in, so editors hear raw key events");
        return None;
    }
    let Some(cls) = with_activity(|env, a| env.dex_class(&a.object, a.sdk, INPUT_DEX, "dil.DilInputView", "dil_input.dex")).flatten() else {
        loge("input method bridge: no dil.DilInputView in the dex");
        return None;
    };
    let ok = env.loud().register(
        &cls,
        &[
            Native::new(c"nativeState", c"(ILjava/lang/String;IIII)V", native_state as extern "system" fn(_, _, _, _, _, _, _, _)),
            Native::new(c"nativeAction", c"(II)V", native_action as extern "system" fn(_, _, _, _)),
            Native::new(c"nativeKeyboard", c"(I)V", native_keyboard as extern "system" fn(_, _, _)),
            Native::new(c"nativeInsets", c"()V", native_insets as extern "system" fn(_, _)),
            Native::new(c"nativeDrag", c"(IFFZ)V", native_drag as extern "system" fn(_, _, _, _, _, _)),
        ],
    );
    if !ok {
        loge("input method bridge: RegisterNatives failed");
        return None;
    }
    if !env.has_static(&cls, c"show", SHOW) || !env.has_static(&cls, c"hide", WATCH_INSETS) || !env.has_static(&cls, c"setState", SET_STATE) {
        loge("input method bridge: DilInputView lacks show, hide or setState");
        return None;
    }
    let b = Bridge { watch_insets: env.has_static(&cls, c"watchInsets", WATCH_INSETS), start_drag: env.has_static(&cls, c"startDrag", START_DRAG), class: env.global(&cls)? };
    logi(&format!("input method bridge loaded, {} bytes of dex", INPUT_DEX.len()));
    Some(b)
}

fn bridge() -> Option<&'static Bridge> {
    BRIDGE.get_or_init(|| load(Env::here()?)).as_ref()
}

/// Has the decor view report its insets from now on; false where the app carries no dex.
pub(crate) fn start_insets_watch() -> bool {
    let on = bridge().filter(|b| b.watch_insets).is_some_and(|b| with_activity(|env, a| env.loud().s_void(&b.class, c"watchInsets", WATCH_INSETS, &[Val::L(&a.object)])) == Some(true));
    if on {
        logi("insets: the decor view reports them");
    }
    on
}

// ---- the editor's side, on the frame thread -----------------------------------------------------

/// EditorInfo.inputType for an editor, from its echo mode and the input method hints, as
/// as Android has them.
fn input_type_of(t: &ImeState) -> i32 {
    let h = t.input_method_hints;
    let hidden = t.echo_mode != EchoMode::Normal || h & 0x1 != 0;
    let secret = if hidden { 0x10 } else { 0 };
    if h & 0x10000 != 0 {
        return 0x2 | secret; // ImhDigitsOnly
    }
    if h & 0x20000 != 0 {
        return 0x2 | 0x1000 | 0x2000 | secret; // ImhFormattedNumbersOnly
    }
    if h & 0x100000 != 0 {
        return 0x3; // ImhDialableCharactersOnly
    }
    if h & 0x80 != 0 {
        return 0x4 | 0x10; // ImhDate
    }
    if h & 0x100 != 0 {
        return 0x4 | 0x20; // ImhTime
    }
    let mut ty = 0x1; // TYPE_CLASS_TEXT
    if h & 0x200000 != 0 {
        ty |= 0x20; // an email address
    } else if h & 0x400000 != 0 {
        ty |= 0x10; // a URI
    }
    if hidden {
        ty = (ty & !0xFF0) | 0x80; // a password
    }
    if h & (0x40 | 0x2) != 0 {
        ty |= 0x80000; // no suggestions
    }
    if h & (0x10 | 0x40000) != 0 {
        ty |= 0x1000; // capitals
    } else if h & (0x4 | 0x20 | 0x80000) == 0 && !hidden {
        ty |= 0x4000; // a capital to start each sentence
    }
    if h & 0x400 != 0 || t.multi_line {
        ty |= 0x20000; // more than one line
    }
    ty
}

/// Done -- or, for more than one line, an Enter that types a break -- and never the
/// full-screen extracted editor a landscape phone shows.
fn ime_options_of(t: &ImeState) -> i32 {
    let o = if t.multi_line { 0x1 | 0x4000_0000 } else { 0x6 } | 0x1000_0000 | 0x200_0000;
    if t.input_method_hints & 0x2 != 0 { o | 0x100_0000 } else { o } // nothing learned from it
}

/// A code-point position as a UTF-16 one.
fn utf16_units(s: &str, cps: i32) -> i32 {
    s.chars().take(cps.max(0) as usize).map(|c| c.len_utf16() as i32).sum()
}

/// What the editors said since the last frame: shown, hidden, changed by something other
/// than the input method.
pub(crate) fn notices(cx: &mut Cx) {
    for (id, n) in cx.tree.take_ime_notices() {
        match n {
            ImeNotice::Show => {
                TARGET.with(|t| t.set(Some(id)));
                let session = {
                    let mut b = inbox();
                    *b = Inbox::default();
                    SESSION.fetch_add(1, Ordering::AcqRel) + 1
                };
                let (Some(b), Some(st)) = (bridge(), cx.tree.ime_state(id)) else { continue };
                with_activity(|env, a| {
                    let Some(text) = env.jstring(&st.text) else { return };
                    let (ss, se) = (utf16_units(&st.text, st.sel_start), utf16_units(&st.text, st.sel_end));
                    env.loud().s_void(&b.class, c"show", SHOW, &[Val::L(&a.object), Val::I(session), Val::I(input_type_of(&st)), Val::I(ime_options_of(&st)), Val::L(&text), Val::I(ss), Val::I(se)]);
                });
            }
            ImeNotice::Hide => {
                if TARGET.with(Cell::get) != Some(id) {
                    continue;
                }
                forget_target();
                *inbox() = Inbox::default();
                // (never loaded for the sake of hiding what was not shown)
                if let Some(Some(b)) = BRIDGE.get() {
                    with_activity(|env, a| env.loud().s_void(&b.class, c"hide", WATCH_INSETS, &[Val::L(&a.object)]));
                }
            }
            ImeNotice::Update { restart } => {
                let Some(Some(b)) = BRIDGE.get() else { continue };
                if TARGET.with(Cell::get) != Some(id) {
                    continue;
                }
                // whatever the input method sent before this is stale now: the editor wins
                inbox().said = None;
                let Some(st) = cx.tree.ime_state(id) else { continue };
                with_activity(|env, a| {
                    let Some(text) = env.jstring(&st.text) else { return };
                    let (ss, se) = (utf16_units(&st.text, st.sel_start), utf16_units(&st.text, st.sel_end));
                    env.loud().s_void(&b.class, c"setState", SET_STATE, &[Val::L(&a.object), Val::L(&text), Val::I(ss), Val::I(se), Val::Z(restart)]);
                });
            }
        }
    }
}

/// Before the frame is built: what the input method did goes to the editor it serves.
pub(crate) fn poll(cx: &mut Cx, c: &Ctx, screen: &mut dyn AnyComponent) {
    let Some(id) = TARGET.with(Cell::get) else { return };
    let got = std::mem::take(&mut *inbox());
    if got.said.is_none() && got.actions == 0 {
        return;
    }
    screen.dispatch_with(cx, c, &mut |cx, d| {
        if let Some(s) = &got.said {
            textinput::ime_apply(cx, d, id, &s.text, s.sel.0, s.sel.1, s.compose.0, s.compose.1);
        }
        for _ in 0..got.actions {
            textinput::ime_action(cx, d, id);
        }
    });
}

// ---- an Automatic drag going out ----------------------------------------------------------------------

thread_local! {
    static DRAGGING: Cell<bool> = const { Cell::new(false) };
}

pub(crate) fn install_drag(cx: &mut Cx) {
    rdil_ui::drop::OUT_HOST.set(drag_out);
    cx.frame_tasks().add(drag_pump);
}

/// `s` with each %XX of two hex digits made the byte it names.
fn percent_decoded(s: &str) -> String {
    let b = s.as_bytes();
    let hex = |i: usize| b.get(i).and_then(|c| (*c as char).to_digit(16));
    let (mut out, mut i) = (Vec::with_capacity(b.len()), 0);
    while i < b.len() {
        match (b[i], hex(i + 1), hex(i + 2)) {
            (b'%', Some(h), Some(l)) => {
                out.push((h * 16 + l) as u8);
                i += 3;
            }
            (c, ..) => {
                out.push(c);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// DilInputView.startDrag() makes it the decor view's View.startDragAndDrop(), global, with
/// its URIs readable by whoever takes it: a file URL under the files directory goes as the
/// FileProvider's content: URI, a file anywhere else is left out, and any other URL goes
/// as it is. The system has the finger from there, and cancels the press it was in.
fn drag_out(_: &mut Tree, out: &DragOut) -> bool {
    let Some(b) = bridge().filter(|b| b.start_drag) else { return false };
    if DRAGGING.with(Cell::get) {
        return false;
    }
    let (mimes, texts): (Vec<&str>, Vec<&str>) = out.data.iter().map(|(m, t)| (m.as_str(), t.as_str())).unzip();
    let files = activity::files_dir();
    let mut uris = Vec::new();
    for u in &out.urls {
        let Some(path) = u.strip_prefix("file://") else {
            uris.push(u.clone());
            continue;
        };
        let path = percent_decoded(path);
        if let Some(rel) = path.strip_prefix(&files).and_then(|r| r.strip_prefix('/')).filter(|_| !files.is_empty()) {
            uris.extend(crate::intents::content_uri_for(rel));
        }
    }
    if mimes.is_empty() && uris.is_empty() {
        return false;
    }
    DRAG_REPORTS.lock().unwrap_or_else(|p| p.into_inner()).clear();
    let ok = with_activity(|env, a| {
        let (m, t, u) = (env.strings(&mimes)?, env.strings(&texts)?, env.strings(&uris)?);
        env.loud().s_void(&b.class, c"startDrag", START_DRAG, &[Val::L(&a.object), Val::L(&m), Val::L(&t), Val::L(&u)]).then_some(())
    });
    if ok.flatten().is_none() {
        loge("drag out: startDrag failed");
        return false;
    }
    DRAGGING.with(|d| d.set(true));
    true
}

/// What the decor view heard of it since the last frame.
fn drag_pump(cx: &mut Cx) {
    if !rdil_ui::drop::used() || !DRAGGING.with(Cell::get) {
        return;
    }
    let reports = std::mem::take(&mut *DRAG_REPORTS.lock().unwrap_or_else(|p| p.into_inner()));
    for (what, x, y, result) in reports {
        match what {
            1..=3 => cx.tree.drag_out_over(what, Vec2::new(x, y)),
            4 => {
                cx.tree.drag_out_over(2, Vec2::new(0.0, 0.0));
                DRAGGING.with(|d| d.set(false));
                cx.tree.drag_out_ended(result);
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn positions_among_code_points() {
        let u: Vec<u16> = "a\u{1F600}b".encode_utf16().collect();
        assert_eq!([0, 1, 2, 3, 4, 9, -1].map(|p| code_points(&u, p)), [0, 1, 1, 2, 3, 3, -1]);
        assert_eq!(utf16_units("a\u{1F600}b", 2), 3);
    }

    #[test]
    fn percent() {
        assert_eq!(percent_decoded("/a%20b%zz"), "/a b%zz");
    }
}
