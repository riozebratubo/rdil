//! AppKit for rdil's Mac host (DIL's dil/support/macos/dil_desktop_cocoa.mm): the view,
//! window and delegate classes, made at run time (D73); the windows rdil opens and what
//! each one reports; the loop's hooks; the input method's half that AppKit asks
//! synchronously.
//!
//! The surface is safe and has no Objective-C type in it: a window is a [`ViewId`], what
//! the views heard is a queue of [`Event`]s, and what a window's state is ([`ViewState`])
//! is read by the host once a frame. AppKit calls the classes' methods on the main thread,
//! from inside `[NSApp run]`; each method borrows this module's state only for as long as
//! it writes to it, and never while it sends a message that could call back into another
//! method (a resize's `setFrameSize:`, `interpretKeyEvents:`'s `insertText:`).

#![allow(clippy::undocumented_unsafe_blocks, clippy::missing_transmute_annotations, unused_unsafe)]

use super::cf;
use super::objc::{self, Bool, Class, ENC_RANGE, ENC_RECT, Id, Imp, NO, NSPoint, NSRange, NSRect, NSSize, Obj, Sel, YES, msg, msg_super, sel};
use core::ffi::{CStr, c_void};
use core::ptr::null_mut;
use std::cell::{Cell, RefCell};

/// An autorelease pool for the length of a scope (what `main` runs in).
pub use super::objc::Pool as AutoreleasePool;

// ---- AppKit's numbers ----

const STYLE_BORDERLESS: usize = 0;
const STYLE_TITLED: usize = 1;
const STYLE_CLOSABLE: usize = 1 << 1;
const STYLE_MINIATURIZABLE: usize = 1 << 2;
const STYLE_RESIZABLE: usize = 1 << 3;
const STYLE_NONACTIVATING_PANEL: usize = 1 << 7;
const STYLE_FULL_SCREEN: usize = 1 << 14;
const STYLE_FULL_SIZE_CONTENT: usize = 1 << 15;
const BACKING_BUFFERED: usize = 2;
const COLLECTION_FULL_SCREEN_PRIMARY: usize = 1 << 7;
const TABBING_DISALLOWED: isize = 2;
const LEVEL_FLOATING: isize = 3;
const LEVEL_POPUP_MENU: isize = 101;
const WINDOW_ABOVE: isize = 1;
const OCCLUSION_VISIBLE: usize = 1 << 1;
const VIEW_WIDTH_SIZABLE: usize = 2;
const VIEW_HEIGHT_SIZABLE: usize = 16;
const REDRAW_DURING_VIEW_RESIZE: isize = 2;
const TRACK_ENTERED_EXITED: usize = 1;
const TRACK_MOVED: usize = 2;
const TRACK_ACTIVE_ALWAYS: usize = 0x80;
const TRACK_IN_VISIBLE_RECT: usize = 0x200;
const EVENT_FLAGS_CHANGED: usize = 12;
const EVENT_APPLICATION_DEFINED: usize = 15;
const PHASE_BEGAN: usize = 1;
const PHASE_ENDED: usize = 8;
const PHASE_CANCELLED: usize = 16;
const DRAG_NONE: usize = 0;
const DRAG_COPY: usize = 1;

pub const FLAG_CAPS_LOCK: u64 = 1 << 16;
pub const FLAG_SHIFT: u64 = 1 << 17;
pub const FLAG_CONTROL: u64 = 1 << 18;
pub const FLAG_OPTION: u64 = 1 << 19;
pub const FLAG_COMMAND: u64 = 1 << 20;

pub const PB_STRING: &str = "public.utf8-plain-text";
pub const PB_FILE_URL: &str = "public.file-url";
pub const PB_URL: &str = "public.url";
pub const PB_HTML: &str = "public.html";
pub const PB_PNG: &str = "public.png";
pub const PB_TIFF: &str = "public.tiff";

#[link(name = "AppKit", kind = "framework")]
unsafe extern "C" {}

#[link(name = "QuartzCore", kind = "framework")]
unsafe extern "C" {}

#[link(name = "Metal", kind = "framework")]
unsafe extern "C" {
    fn MTLCreateSystemDefaultDevice() -> Id;
}

// ---- what the host sees ----

/// One of rdil's windows: the main one is 0.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct ViewId(pub u32);

impl ViewId {
    pub const MAIN: ViewId = ViewId(0);
}

/// What draws into a window.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Surface {
    /// an OpenGL 4.1 core context (NSOpenGLContext), sharing the main window's objects
    #[default]
    Gl,
    /// a CAMetalLayer
    Metal,
}

/// A window as AppKit last reported it (DIL's host::Window): written by the classes'
/// methods, read and cleared by the host.
#[derive(Clone, Debug, Default)]
pub struct ViewState {
    /// the drawable, px
    pub fb_w: i32,
    pub fb_h: i32,
    /// px per point
    pub scale: f32,
    pub logical_w: i32,
    pub logical_h: i32,
    pub maximised: bool,
    pub fullscreen: bool,
    /// the keyboard's
    pub active: bool,
    /// minimised, or out of sight
    pub suspended: bool,
    pub configured: bool,
    pub close_requested: bool,
    /// the size, the scale or the place changed since the host cleared this
    pub resized: bool,
    pub moved: bool,
    pub wants_frame: bool,
    /// a child's content top-left on the desktop, in the main window's px
    pub x: i32,
    pub y: i32,
    pub has_pos: bool,
    pub pointer_inside: bool,
}

/// What the views and the application heard, in order.
#[derive(Clone, Debug)]
pub enum Event {
    /// A mouse button (0 left, 1 right, 2 middle, 3 and 4 the side buttons), at px.
    /// `flags` are NSEventModifierFlags. A left press with Control is already the right.
    Button { view: ViewId, down: bool, button: i32, x: f32, y: f32, flags: u64 },
    /// The pointer at px.
    Move { view: ViewId, x: f32, y: f32 },
    /// The pointer left the view.
    Exit { view: ViewId },
    /// A wheel or a trackpad: notches (a trackpad's points / 40), positive away from the
    /// person and to the right as Windows counts them.
    Wheel { view: ViewId, x: f32, y: f32, dx: f32, dy: f32 },
    /// A trackpad pinch or rotation as two touch points (ids 100, 101): 0 press, 1 move,
    /// 2 release.
    Touch { view: ViewId, id: i32, phase: u8, x: f32, y: f32 },
    /// Smart zoom: a double-click at px.
    DoubleClick { view: ViewId, x: f32, y: f32 },
    /// A swipe right: Back.
    SwipeBack { view: ViewId },
    /// A key: its virtual key code, what it types with no modifier (`bare`), the text it
    /// types (empty for a shortcut, a function key or a release), NSEventModifierFlags.
    Key { view: ViewId, down: bool, code: u16, bare: String, text: String, flags: u64, repeat: bool },
    /// The input method: composed text, or the preedit shown inline ("" ends it).
    ImeCommit(String),
    ImePreedit(String),
    /// The Edit menu's commands, for the editor with focus.
    Edit(EditCommand),
    /// Something dragged from another app over a view, at px.
    DragOver { view: ViewId, x: f32, y: f32 },
    DragExit { view: ViewId },
    /// ...and dropped: the files it carried, else its text.
    Drop { view: ViewId, x: f32, y: f32, files: Vec<String>, text: String },
    /// A drag of ours going out ended: whether something took it.
    DragOutEnded { taken: bool },
    AppActive(bool),
    AppHidden(bool),
    /// The system's look changed (dark mode, the accent, the locale, the clock).
    Appearance,
    /// Finder or `open` asked for these files, or for a link in one of the app's schemes.
    OpenFiles(Vec<String>),
    OpenUrl(String),
    /// The app's own menu item with this id was chosen.
    MenuItem(i32),
    /// The screens changed, or a window moved to another screen.
    Screens,
    /// A press outside the app, or another app came to the front: menus close.
    DismissPopups,
    /// The Dock icon was clicked with no window up.
    Reopen,
    /// A picker came back: what was chosen (empty: cancelled).
    Picked { ticket: u32, paths: Vec<String> },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditCommand {
    Undo,
    Redo,
    Cut,
    Copy,
    Paste,
    SelectAll,
}

/// The editor the input method speaks for, as the host last said: what AppKit asks for
/// synchronously (NSTextInputClient's ranges, the caret's place, the Edit menu's states).
#[derive(Clone, Debug, Default)]
pub struct ImeState {
    pub text: String,
    /// code points
    pub sel_start: i32,
    pub sel_end: i32,
    pub cursor: i32,
    /// the caret, px in the view that has the keyboard
    pub caret: (f32, f32, f32, f32),
    pub can_undo: bool,
    pub can_redo: bool,
    pub can_paste: bool,
}

#[derive(Clone, Debug, Default)]
pub struct WindowSpec {
    pub title: String,
    /// points
    pub width: i32,
    pub height: i32,
    pub min_w: i32,
    pub min_h: i32,
    /// the content's top-left, points from the main screen's top-left
    pub placed: Option<(i32, i32)>,
    pub maximised: bool,
    /// full-size content under a see-through title bar (MacManifest "titlebar")
    pub transparent_titlebar: bool,
    pub surface: Surface,
}

/// A Window element's window.
#[derive(Clone, Debug, Default)]
pub struct ChildSpec {
    pub title: String,
    /// points
    pub width: i32,
    pub height: i32,
    pub placed: Option<(i32, i32)>,
    pub frameless: bool,
    pub tool: bool,
    pub dialog: bool,
    pub stay_on_top: bool,
    /// whose window it is kept above and centred over (None: the main one)
    pub owner: Option<ViewId>,
    pub independent: bool,
    /// an AppBarWindow's: docked by [`dock`], on every Space, over apps' windows
    pub appbar: bool,
    pub appbar_takes_focus: bool,
}

/// A popup's window: its frame in its owner's px, see-through round `pad`.
#[derive(Clone, Copy, Debug, Default)]
pub struct PopupSpec {
    pub owner: Option<ViewId>,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub pad: f32,
    /// a tooltip: every press goes through
    pub passive: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Main,
    Child,
    Popup,
}

struct Slot {
    kind: Kind,
    window: Obj,
    view: Obj,
    delegate: Obj,
    tracking: Obj,
    gl: Obj,
    gl_resized: bool,
    metal: Id,
    st: ViewState,
    /// the window it is kept above (a child's), or the owner it is a child window of (a popup's)
    above: Id,
    owner: Id,
    /// a popup's content inside its window, px; a tooltip lets presses through
    content: (f32, f32, f32, f32),
    passive: bool,
    // keys and the input method
    marked: String,
    in_key_down: bool,
    key_used: bool,
    ctrl_right: bool,
    // a pinch or rotation, as two points round where it began
    gesturing: bool,
    g: (f32, f32, f32, f32),
    /// an AppBarWindow's
    bar: Option<Bar>,
}

/// An AppBarWindow's window (DIL's CocoaChild bar_*).
#[derive(Clone, Copy, Debug, Default)]
struct Bar {
    takes_focus: bool,
    /// docked again at the next frame: its screens, Space or the app in front changed
    stale: bool,
    /// ordered out for a full-screen app
    aside: bool,
    shown: bool,
    /// where dock() put it: put back there after AppKit orders it front (it may move a
    /// panel off the screen's bottom edge as it shows)
    rect: NSRect,
}

impl Drop for Slot {
    /// Its objects forget the slot before they are let go of: a view's dealloc (when this
    /// module's state goes with the thread, at exit) calls methods of rdil's classes, which
    /// must then find nothing of rdil's -- not this state, half destroyed.
    fn drop(&mut self) {
        let c = classes();
        objc::slot_set(self.view.id(), c.view_slot, 0);
        objc::slot_set(self.delegate.id(), c.delegate_slot, 0);
        let w = self.window.id();
        objc::slot_set(w, window_slot_of(&c, w), 0);
    }
}

struct State {
    slots: Vec<Option<Slot>>,
    events: Vec<Event>,
    ime: Option<ImeState>,
    drag_verdict: bool,
    /// where an Automatic drag starts from: the last press or drag, and its view
    drag_event: Obj,
    drag_view: Option<ViewId>,
    drag_out_pending: bool,
    lp: cf::Loop,
    share_gl: Id,
    awake: cf::Awake,
    cursor: i32,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State {
        slots: Vec::new(),
        events: Vec::new(),
        ime: None,
        drag_verdict: false,
        drag_event: Obj::NONE,
        drag_view: None,
        drag_out_pending: false,
        lp: cf::Loop::new(),
        share_gl: null_mut(),
        awake: cf::Awake::default(),
        cursor: -1,
    });
    static FRAME: Cell<Option<fn()>> = const { Cell::new(None) };
    static IN_FRAME: Cell<bool> = const { Cell::new(false) };
    static RUNNING: Cell<bool> = const { Cell::new(false) };
    /// drawing for a step of a live resize: no wait for the display's tick
    static RESIZE_FRAME: Cell<bool> = const { Cell::new(false) };
    static CLASSES: Cell<Option<Classes>> = const { Cell::new(None) };
}

fn with<R>(f: impl FnOnce(&mut State) -> R) -> R {
    STATE.with(|s| f(&mut s.borrow_mut()))
}

fn push(e: Event) {
    with(|s| {
        // capped: a host that draws no frames (minimised) takes none of them
        if s.events.len() < 4096 {
            s.events.push(e);
        }
    });
    cf::wake();
}

fn slot<R>(v: ViewId, f: impl FnOnce(&mut Slot) -> R) -> Option<R> {
    with(|s| s.slots.get_mut(v.0 as usize).and_then(Option::as_mut).map(f))
}

fn window_of(v: ViewId) -> Id {
    slot(v, |s| s.window.id()).unwrap_or(null_mut())
}

fn view_of(v: ViewId) -> Id {
    slot(v, |s| s.view.id()).unwrap_or(null_mut())
}

fn dirty(v: ViewId) {
    slot(v, |s| s.st.wants_frame = true);
    cf::wake();
}

/// The host's clock, seconds.
pub fn now() -> f64 {
    static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    START.get_or_init(std::time::Instant::now).elapsed().as_secs_f64()
}

// ---- the loop ----

/// Runs `[NSApp run]` until [`stop`]; `frame` is called on the main thread whenever the run
/// loop is about to wait (after events, a wake, a timer or a display-link tick).
pub fn run(frame: fn()) {
    FRAME.set(Some(frame));
    with(|s| s.lp.install());
    RUNNING.set(true);
    cf::wake();
    let app = msg!(Id; objc::class(c"NSApplication"), "sharedApplication");
    msg!((); app, "run");
    RUNNING.set(false);
}

/// Ends [`run`] after the current pass.
pub fn stop() {
    if !RUNNING.get() {
        return;
    }
    let app = msg!(Id; objc::class(c"NSApplication"), "sharedApplication");
    msg!((); app, "stop:", null_mut() => Id);
    // stop: takes effect after the next event: one is posted so run returns now
    let e: Id = msg!(Id; objc::class(c"NSEvent"), "otherEventWithType:location:modifierFlags:timestamp:windowNumber:context:subtype:data1:data2:",
        EVENT_APPLICATION_DEFINED => usize, NSPoint::default() => NSPoint, 0usize => usize, 0.0f64 => f64, 0isize => isize, null_mut() => Id, 0i16 => i16, 0isize => isize, 0isize => isize);
    msg!((); app, "postEvent:atStart:", e => Id, YES => Bool);
}

pub(crate) fn loop_turn() {
    if IN_FRAME.get() {
        return;
    }
    let Some(f) = FRAME.get() else { return };
    IN_FRAME.set(true);
    let pool = objc::Pool::new();
    f();
    drop(pool);
    IN_FRAME.set(false);
}

/// Whether the frame being drawn is a live resize's step, which waits for no tick.
pub fn resize_frame() -> bool {
    RESIZE_FRAME.get()
}

pub(crate) fn timer_fired() {
    with(|s| s.lp.timer_done());
}

/// Wakes the loop from any thread.
pub fn request() {
    cf::wake();
}

/// The frame runs again at `t` ([`now`]'s clock) at the latest; infinity cancels.
pub fn wake_at(t: f64) {
    let n = now();
    with(|s| s.lp.wake_at(t, n));
}

/// While on, the display link ticks once a refresh and wakes the loop each time.
pub fn animate(on: bool) {
    let display = if on { display_number(screen_of_window(window_of(ViewId::MAIN))) } else { 0 };
    with(|s| s.lp.animate(on, display));
}

pub fn ticks() -> u64 {
    cf::ticks()
}

pub fn link_on() -> bool {
    cf::link_on()
}

/// The display link's refresh period, seconds; 0 before it ran.
pub fn link_period() -> f64 {
    with(|s| s.lp.period())
}

/// What the views heard since the last call.
pub fn take_events() -> Vec<Event> {
    with(|s| std::mem::take(&mut s.events))
}

/// A window's state, to read and clear.
pub fn state<R>(v: ViewId, f: impl FnOnce(&mut ViewState) -> R) -> Option<R> {
    slot(v, |s| f(&mut s.st))
}

/// The windows there are, the main one first.
pub fn views() -> Vec<ViewId> {
    with(|s| s.slots.iter().enumerate().filter(|(_, x)| x.is_some()).map(|(i, _)| ViewId(i as u32)).collect())
}

// ---- the classes ----

#[derive(Clone, Copy)]
struct Classes {
    view: Class,
    window: Class,
    panel: Class,
    /// an AppBarWindow's: a non-activating panel taking the keyboard only when asked
    bar: Class,
    delegate: Class,
    view_slot: isize,
    delegate_slot: isize,
    window_slot: isize,
    panel_slot: isize,
    bar_slot: isize,
}

/// A name of this copy of rdil's: the preview loads its world again under a new name each
/// build, and an Objective-C class name is the process's.
fn class_name(base: &str) -> std::ffi::CString {
    static MARK: u8 = 0;
    std::ffi::CString::new(format!("{base}_{:x}", core::ptr::from_ref(&MARK) as usize)).unwrap_or_default()
}

fn classes() -> Classes {
    if let Some(c) = CLASSES.get() {
        return c;
    }
    let c = make_classes();
    CLASSES.set(Some(c));
    c
}

macro_rules! imp {
    ($f:expr) => {
        unsafe { core::mem::transmute::<*const (), Imp>($f as *const ()) }
    };
}

fn enc(s: &str) -> std::ffi::CString {
    std::ffi::CString::new(s).unwrap_or_default()
}

fn make_classes() -> Classes {
    // the view
    let mut b = objc::ClassBuilder::new(&class_name("RdilView"), c"NSView").expect("NSView");
    b.add_slot(c"rdil");
    b.add_protocol(c"NSTextInputClient");
    b.add_protocol(c"NSDraggingSource");
    let rect_arg = enc(&format!("@@:{ENC_RECT}"));
    let size_arg = enc(&format!("v@:{}", objc::ENC_SIZE));
    let point_hit = enc(&format!("@@:{}", objc::ENC_POINT));
    let range_ret = enc(&format!("{ENC_RANGE}@:"));
    let insert = enc(&format!("v@:@{ENC_RANGE}"));
    let set_marked = enc(&format!("v@:@{ENC_RANGE}{ENC_RANGE}"));
    let attr_sub = enc(&format!("@@:{ENC_RANGE}^{ENC_RANGE}"));
    let first_rect = enc(&format!("{ENC_RECT}@:{ENC_RANGE}^{ENC_RANGE}"));
    let char_index = enc(&format!("Q@:{}", objc::ENC_POINT));
    let ended_at = enc(&format!("v@:@{}Q", objc::ENC_POINT));
    unsafe {
        b.add(sel!("isFlipped"), imp!(v_yes as extern "C" fn(Id, Sel) -> Bool), c"c@:");
        b.add(sel!("acceptsFirstResponder"), imp!(v_yes as extern "C" fn(Id, Sel) -> Bool), c"c@:");
        b.add(sel!("acceptsFirstMouse:"), imp!(v_yes1 as extern "C" fn(Id, Sel, Id) -> Bool), c"c@:@");
        b.add(sel!("isOpaque"), imp!(v_is_opaque as extern "C" fn(Id, Sel) -> Bool), c"c@:");
        b.add(sel!("wantsUpdateLayer"), imp!(v_wants_update_layer as extern "C" fn(Id, Sel) -> Bool), c"c@:");
        b.add(sel!("updateLayer"), imp!(v_update_layer as extern "C" fn(Id, Sel)), c"v@:");
        b.add(sel!("makeBackingLayer"), imp!(v_make_backing_layer as extern "C" fn(Id, Sel) -> Id), c"@@:");
        b.add(sel!("setFrameSize:"), imp!(v_set_frame_size as extern "C" fn(Id, Sel, NSSize)), &size_arg);
        b.add(sel!("viewWillStartLiveResize"), imp!(v_will_start_live_resize as extern "C" fn(Id, Sel)), c"v@:");
        b.add(sel!("viewDidEndLiveResize"), imp!(v_did_end_live_resize as extern "C" fn(Id, Sel)), c"v@:");
        b.add(sel!("viewDidChangeBackingProperties"), imp!(v_did_change_backing as extern "C" fn(Id, Sel)), c"v@:");
        b.add(sel!("viewDidMoveToWindow"), imp!(v_did_move_to_window as extern "C" fn(Id, Sel)), c"v@:");
        b.add(sel!("updateTrackingAreas"), imp!(v_update_tracking as extern "C" fn(Id, Sel)), c"v@:");
        b.add(sel!("hitTest:"), imp!(v_hit_test as extern "C" fn(Id, Sel, NSPoint) -> Id), &point_hit);
        let _ = &rect_arg;
        for (name, f) in [
            (sel!("mouseDown:"), v_mouse_down as extern "C" fn(Id, Sel, Id)),
            (sel!("mouseUp:"), v_button_up),
            (sel!("rightMouseDown:"), v_button_down),
            (sel!("rightMouseUp:"), v_button_up),
            (sel!("otherMouseDown:"), v_button_down),
            (sel!("otherMouseUp:"), v_button_up),
            (sel!("mouseMoved:"), v_moved),
            (sel!("mouseDragged:"), v_dragged),
            (sel!("rightMouseDragged:"), v_moved),
            (sel!("otherMouseDragged:"), v_moved),
            (sel!("mouseEntered:"), v_moved),
            (sel!("mouseExited:"), v_exited),
            (sel!("scrollWheel:"), v_scroll),
            (sel!("magnifyWithEvent:"), v_magnify),
            (sel!("rotateWithEvent:"), v_rotate),
            (sel!("smartMagnifyWithEvent:"), v_smart_magnify),
            (sel!("swipeWithEvent:"), v_swipe),
            (sel!("keyDown:"), v_key_down),
            (sel!("keyUp:"), v_key_up),
            (sel!("flagsChanged:"), v_flags_changed),
            (sel!("cancelOperation:"), v_nothing1),
            (sel!("draggingExited:"), v_drag_exited),
            (sel!("dilNothing:"), v_nothing1),
        ] {
            b.add(name, imp!(f), c"v@:@");
        }
        b.add(sel!("wantsScrollEventsForSwipeTrackingOnAxis:"), imp!(v_swipe_axis as extern "C" fn(Id, Sel, isize) -> Bool), c"c@:q");
        // NSTextInputClient
        b.add(sel!("insertText:replacementRange:"), imp!(v_insert_text as extern "C" fn(Id, Sel, Id, NSRange)), &insert);
        b.add(sel!("doCommandBySelector:"), imp!(v_do_command as extern "C" fn(Id, Sel, Sel)), c"v@::");
        b.add(sel!("setMarkedText:selectedRange:replacementRange:"), imp!(v_set_marked as extern "C" fn(Id, Sel, Id, NSRange, NSRange)), &set_marked);
        b.add(sel!("unmarkText"), imp!(v_unmark as extern "C" fn(Id, Sel)), c"v@:");
        b.add(sel!("selectedRange"), imp!(v_selected_range as extern "C" fn(Id, Sel) -> NSRange), &range_ret);
        b.add(sel!("markedRange"), imp!(v_marked_range as extern "C" fn(Id, Sel) -> NSRange), &range_ret);
        b.add(sel!("hasMarkedText"), imp!(v_has_marked as extern "C" fn(Id, Sel) -> Bool), c"c@:");
        b.add(sel!("attributedSubstringForProposedRange:actualRange:"), imp!(v_attributed_sub as extern "C" fn(Id, Sel, NSRange, *mut NSRange) -> Id), &attr_sub);
        b.add(sel!("validAttributesForMarkedText"), imp!(v_valid_attrs as extern "C" fn(Id, Sel) -> Id), c"@@:");
        b.add(sel!("firstRectForCharacterRange:actualRange:"), imp!(v_first_rect as extern "C" fn(Id, Sel, NSRange, *mut NSRange) -> NSRect), &first_rect);
        b.add(sel!("characterIndexForPoint:"), imp!(v_char_index as extern "C" fn(Id, Sel, NSPoint) -> usize), &char_index);
        // drags in and out
        b.add(sel!("draggingEntered:"), imp!(v_drag_entered as extern "C" fn(Id, Sel, Id) -> usize), c"Q@:@");
        b.add(sel!("draggingUpdated:"), imp!(v_drag_updated as extern "C" fn(Id, Sel, Id) -> usize), c"Q@:@");
        b.add(sel!("performDragOperation:"), imp!(v_perform_drag as extern "C" fn(Id, Sel, Id) -> Bool), c"c@:@");
        b.add(sel!("draggingSession:sourceOperationMaskForDraggingContext:"), imp!(v_drag_source_mask as extern "C" fn(Id, Sel, Id, isize) -> usize), c"Q@:@q");
        b.add(sel!("draggingSession:endedAtPoint:operation:"), imp!(v_drag_ended as extern "C" fn(Id, Sel, Id, NSPoint, usize)), &ended_at);
    }
    let view = b.register();

    // the windows: a plain one, and a panel for popups that never takes the keyboard
    let mut w = objc::ClassBuilder::new(&class_name("RdilWindow"), c"NSWindow").expect("NSWindow");
    w.add_slot(c"rdil");
    unsafe {
        w.add(sel!("canBecomeKeyWindow"), imp!(w_can_become as extern "C" fn(Id, Sel) -> Bool), c"c@:");
        w.add(sel!("canBecomeMainWindow"), imp!(w_can_become as extern "C" fn(Id, Sel) -> Bool), c"c@:");
    }
    let window = w.register();
    let mut p = objc::ClassBuilder::new(&class_name("RdilPopupPanel"), c"NSPanel").expect("NSPanel");
    p.add_slot(c"rdil");
    unsafe {
        p.add(sel!("canBecomeKeyWindow"), imp!(v_no as extern "C" fn(Id, Sel) -> Bool), c"c@:");
        p.add(sel!("canBecomeMainWindow"), imp!(v_no as extern "C" fn(Id, Sel) -> Bool), c"c@:");
    }
    let panel = p.register();
    let mut b = objc::ClassBuilder::new(&class_name("RdilBarPanel"), c"NSPanel").expect("NSPanel");
    b.add_slot(c"rdil");
    unsafe {
        b.add(sel!("canBecomeKeyWindow"), imp!(bar_can_become_key as extern "C" fn(Id, Sel) -> Bool), c"c@:");
        b.add(sel!("canBecomeMainWindow"), imp!(v_no as extern "C" fn(Id, Sel) -> Bool), c"c@:");
    }
    let bar = b.register();

    // the window delegate
    let mut d = objc::ClassBuilder::new(&class_name("RdilWindowDelegate"), c"NSObject").expect("NSObject");
    d.add_slot(c"rdil");
    d.add_protocol(c"NSWindowDelegate");
    unsafe {
        d.add(sel!("windowShouldClose:"), imp!(d_should_close as extern "C" fn(Id, Sel, Id) -> Bool), c"c@:@");
        for (name, f) in [
            (sel!("windowDidBecomeKey:"), d_became_key as extern "C" fn(Id, Sel, Id)),
            (sel!("windowDidResignKey:"), d_resigned_key),
            (sel!("windowDidMiniaturize:"), d_miniaturized),
            (sel!("windowDidDeminiaturize:"), d_deminiaturized),
            (sel!("windowDidEnterFullScreen:"), d_entered_full),
            (sel!("windowDidExitFullScreen:"), d_exited_full),
            (sel!("windowDidMove:"), d_moved),
            (sel!("windowDidResize:"), d_resized),
            (sel!("windowWillStartLiveResize:"), d_will_start_live_resize),
            (sel!("windowDidChangeBackingProperties:"), d_backing),
            (sel!("windowDidChangeScreen:"), d_screen),
            (sel!("windowDidChangeOcclusionState:"), d_occlusion),
        ] {
            d.add(name, imp!(f), c"v@:@");
        }
    }
    let delegate = d.register();
    Classes {
        view,
        window,
        panel,
        bar,
        delegate,
        view_slot: objc::slot_offset(view, c"rdil"),
        delegate_slot: objc::slot_offset(delegate, c"rdil"),
        window_slot: objc::slot_offset(window, c"rdil"),
        panel_slot: objc::slot_offset(panel, c"rdil"),
        bar_slot: objc::slot_offset(bar, c"rdil"),
    }
}

/// Where a window of ours keeps its ViewId: each class has its own ivar.
fn window_slot_of(c: &Classes, w: Id) -> isize {
    let k = objc::class_of(w);
    if k == c.panel {
        c.panel_slot
    } else if k == c.bar {
        c.bar_slot
    } else {
        c.window_slot
    }
}

extern "C" fn bar_can_become_key(this: Id, _: Sel) -> Bool {
    let v = id_of(this, classes().bar_slot);
    objc::yes(v.and_then(|v| slot(v, |s| s.bar.as_ref().is_some_and(|b| b.takes_focus))).unwrap_or(false))
}

/// The ViewId an object of ours carries (its slot holds the index + 1).
fn id_of(obj: Id, offset: isize) -> Option<ViewId> {
    let v = objc::slot_get(obj, offset);
    (v != 0).then(|| ViewId(v as u32 - 1))
}

fn view_id(this: Id) -> Option<ViewId> {
    id_of(this, classes().view_slot)
}

fn delegate_view(this: Id) -> Option<ViewId> {
    id_of(this, classes().delegate_slot)
}

// ---- small methods ----

extern "C" fn v_yes(_: Id, _: Sel) -> Bool {
    YES
}
extern "C" fn v_no(_: Id, _: Sel) -> Bool {
    NO
}
extern "C" fn v_yes1(_: Id, _: Sel, _: Id) -> Bool {
    YES
}
extern "C" fn v_nothing1(_: Id, _: Sel, _: Id) {}

extern "C" fn w_can_become(this: Id, _: Sel) -> Bool {
    // a popup's panel is another class; a plain window of ours takes the keyboard
    let _ = this;
    YES
}

extern "C" fn v_is_opaque(this: Id, _: Sel) -> Bool {
    let popup = view_id(this).and_then(|v| slot(v, |s| s.kind == Kind::Popup)).unwrap_or(false);
    objc::yes(!popup)
}

extern "C" fn v_wants_update_layer(this: Id, _: Sel) -> Bool {
    let metal = view_id(this).and_then(|v| slot(v, |s| !s.metal.is_null())).unwrap_or(false);
    objc::yes(metal)
}

extern "C" fn v_update_layer(this: Id, _: Sel) {
    if let Some(v) = view_id(this) {
        dirty(v);
    }
}

thread_local! {
    /// set while a Metal view is being made: its backing layer is a CAMetalLayer
    static MAKING_METAL: Cell<(bool, bool)> = const { Cell::new((false, false)) };
    static MADE_LAYER: Cell<Id> = const { Cell::new(null_mut()) };
}

extern "C" fn v_make_backing_layer(this: Id, _: Sel) -> Id {
    let (metal, popup) = MAKING_METAL.get();
    if !metal {
        return msg_super!(Id; classes().view, this, "makeBackingLayer");
    }
    let device = unsafe { MTLCreateSystemDefaultDevice() };
    let l: Id = msg!(Id; objc::class(c"CAMetalLayer"), "layer");
    msg!((); l, "setDevice:", device => Id);
    objc::release(device);
    msg!((); l, "setPixelFormat:", 80usize => usize);
    msg!((); l, "setFramebufferOnly:", NO => Bool);
    msg!((); l, "setOpaque:", objc::yes(!popup) => Bool);
    msg!((); l, "setPresentsWithTransaction:", NO => Bool);
    msg!((); l, "setDisplaySyncEnabled:", YES => Bool);
    msg!((); l, "setAllowsNextDrawableTimeout:", YES => Bool);
    msg!((); l, "setNeedsDisplayOnBoundsChange:", YES => Bool);
    msg!((); l, "setAutoresizingMask:", 18u32 => u32);
    MADE_LAYER.set(l);
    l
}

/// The view's size, scale and drawable, after AppKit changed one of them.
fn update_size(this: Id) {
    let Some(v) = view_id(this) else { return };
    let b = objc::msg_rect(this, sel!("bounds"));
    let px = objc::msg_rect_rect(this, sel!("convertRectToBacking:"), b);
    let w: Id = msg!(Id; this, "window");
    let scale = if w.is_null() { 1.0 } else { msg!(f64; w, "backingScaleFactor") as f32 };
    let (fw, fh) = (px.size.w.round() as i32, px.size.h.round() as i32);
    let metal = slot(v, |s| {
        let changed = fw != s.st.fb_w || fh != s.st.fb_h || scale != s.st.scale;
        if changed {
            s.st.fb_w = fw;
            s.st.fb_h = fh;
            s.st.scale = scale;
            s.st.logical_w = b.size.w.round() as i32;
            s.st.logical_h = b.size.h.round() as i32;
            s.st.resized = true;
            // GL: at the next frame (gl_begin)
            s.gl_resized = true;
        }
        s.st.configured = fw > 0 && fh > 0;
        (changed && !s.metal.is_null()).then_some(s.metal)
    })
    .flatten();
    if let Some(l) = metal {
        // the drawable's size goes with the next frame's, set here outside any frame
        msg!((); l, "setContentsScale:", f64::from(scale) => f64);
        msg!((); l, "setDrawableSize:", cf::CGSize { width: f64::from(fw), height: f64::from(fh) } => cf::CGSize);
    }
    dirty(v);
}

extern "C" fn v_set_frame_size(this: Id, _: Sel, size: NSSize) {
    msg_super!((); classes().view, this, "setFrameSize:", size => NSSize);
    update_size(this);
}

/// A Metal view's frames shown by the Core Animation transaction that resizes the window, not
/// a refresh after it (metal.rs's present_and_commit).
fn present_with_transaction(v: ViewId, on: bool) {
    if let Some(l) = slot(v, |s| s.metal).filter(|l| !l.is_null()) {
        msg!((); l, "setPresentsWithTransaction:", objc::yes(on) => Bool);
    }
}

extern "C" fn v_will_start_live_resize(this: Id, _: Sel) {
    msg_super!((); classes().view, this, "viewWillStartLiveResize");
    if let Some(v) = view_id(this) {
        present_with_transaction(v, true);
    }
}

extern "C" fn v_did_end_live_resize(this: Id, _: Sel) {
    msg_super!((); classes().view, this, "viewDidEndLiveResize");
    if let Some(v) = view_id(this) {
        present_with_transaction(v, false);
        // the surface made afresh keeps nothing: the frame is drawn even if nothing changed
        slot(v, |s| {
            s.gl_resized = true;
            s.st.resized = true;
        });
    }
    update_size(this);
}

extern "C" fn v_did_change_backing(this: Id, _: Sel) {
    msg_super!((); classes().view, this, "viewDidChangeBackingProperties");
    update_size(this);
}

extern "C" fn v_did_move_to_window(this: Id, _: Sel) {
    msg_super!((); classes().view, this, "viewDidMoveToWindow");
    update_size(this);
}

extern "C" fn v_update_tracking(this: Id, _: Sel) {
    let Some(v) = view_id(this) else { return };
    let old = slot(v, |s| std::mem::replace(&mut s.tracking, Obj::NONE)).unwrap_or(Obj::NONE);
    if !old.is_null() {
        msg!((); this, "removeTrackingArea:", old.id() => Id);
    }
    let a: Id = msg!(Id; objc::class(c"NSTrackingArea"), "alloc");
    let t: Id = msg!(Id; a, "initWithRect:options:owner:userInfo:", NSRect::default() => NSRect, TRACK_ENTERED_EXITED | TRACK_MOVED | TRACK_ACTIVE_ALWAYS | TRACK_IN_VISIBLE_RECT => usize, this => Id, null_mut() => Id);
    msg!((); this, "addTrackingArea:", t => Id);
    slot(v, |s| s.tracking = Obj(t));
    msg_super!((); classes().view, this, "updateTrackingAreas");
}

/// A tooltip lets every press through, and so does the see-through room round a popup.
extern "C" fn v_hit_test(this: Id, _: Sel, p: NSPoint) -> Id {
    if let Some(v) = view_id(this) {
        let popup = slot(v, |s| (s.kind == Kind::Popup).then_some((s.passive, s.content, s.st.scale))).flatten();
        if let Some((passive, c, k)) = popup {
            if passive {
                return null_mut();
            }
            let sup: Id = msg!(Id; this, "superview");
            let q = msg!(NSPoint; this, "convertPoint:fromView:", p => NSPoint, sup => Id);
            let (x, y) = (q.x as f32 * k, q.y as f32 * k);
            if c.2 > 0.0 && (x < c.0 || y < c.1 || x >= c.0 + c.2 || y >= c.1 + c.3) {
                return null_mut();
            }
        }
    }
    msg_super!(Id; classes().view, this, "hitTest:", p => NSPoint)
}

// ---- accessibility (the main view's; super::ax has the elements) ----

/// The view class answers VoiceOver: its accessibility methods added, once (an app built
/// with ACCESSIBILITY; one without has none of this code).
pub(crate) fn install_accessibility() {
    let c = classes();
    let point_hit = enc(&format!("@@:{}", objc::ENC_POINT));
    let mut b = objc::ClassBuilder::existing(c.view);
    unsafe {
        b.add(sel!("isAccessibilityElement"), imp!(v_ax_element as extern "C" fn(Id, Sel) -> Bool), c"c@:");
        b.add(sel!("accessibilityRole"), imp!(v_ax_role as extern "C" fn(Id, Sel) -> Id), c"@@:");
        b.add(sel!("accessibilityChildren"), imp!(v_ax_children as extern "C" fn(Id, Sel) -> Id), c"@@:");
        b.add(sel!("accessibilityHitTest:"), imp!(v_ax_hit as extern "C" fn(Id, Sel, NSPoint) -> Id), &point_hit);
        b.add(sel!("accessibilityFocusedUIElement"), imp!(v_ax_focused as extern "C" fn(Id, Sel) -> Id), c"@@:");
    }
}

fn is_main_view(this: Id) -> bool {
    view_id(this).is_some_and(|v| slot(v, |s| s.kind == Kind::Main).unwrap_or(false))
}

extern "C" fn v_ax_element(this: Id, _: Sel) -> Bool {
    objc::yes(is_main_view(this))
}

extern "C" fn v_ax_role(this: Id, _: Sel) -> Id {
    if is_main_view(this) { objc::ns_string("AXGroup") } else { msg_super!(Id; classes().view, this, "accessibilityRole") }
}

extern "C" fn v_ax_children(this: Id, _: Sel) -> Id {
    if is_main_view(this) { super::ax::view_children() } else { msg_super!(Id; classes().view, this, "accessibilityChildren") }
}

extern "C" fn v_ax_hit(this: Id, _: Sel, p: NSPoint) -> Id {
    if !is_main_view(this) {
        return msg_super!(Id; classes().view, this, "accessibilityHitTest:", p => NSPoint);
    }
    let e = super::ax::view_hit(p);
    if e.is_null() { this } else { e }
}

extern "C" fn v_ax_focused(this: Id, _: Sel) -> Id {
    if !is_main_view(this) {
        return msg_super!(Id; classes().view, this, "accessibilityFocusedUIElement");
    }
    let e = super::ax::view_focused();
    if e.is_null() { this } else { e }
}

// ---- the pointer ----

fn scale_of(this: Id) -> f32 {
    let w: Id = msg!(Id; this, "window");
    if w.is_null() { 1.0 } else { msg!(f64; w, "backingScaleFactor") as f32 }
}

/// The event's place in the view, px.
fn pointer_at(this: Id, e: Id) -> (f32, f32) {
    let loc = msg!(NSPoint; e, "locationInWindow");
    let p = msg!(NSPoint; this, "convertPoint:fromView:", loc => NSPoint, null_mut() => Id);
    let k = scale_of(this);
    (p.x as f32 * k, p.y as f32 * k)
}

fn flags_of(e: Id) -> u64 {
    msg!(usize; e, "modifierFlags") as u64
}

fn button(this: Id, e: Id, down: bool) {
    let Some(v) = view_id(this) else { return };
    let n: isize = msg!(isize; e, "buttonNumber");
    let flags = flags_of(e);
    let (x, y) = pointer_at(this, e);
    let mut b = n as i32;
    if n == 0 {
        // a left press with Control held is the Mac's right click; its release is too
        b = slot(v, |s| {
            if down {
                s.ctrl_right = flags & FLAG_CONTROL != 0;
            }
            let r = s.ctrl_right;
            if !down {
                s.ctrl_right = false;
            }
            if r { 1 } else { 0 }
        })
        .unwrap_or(0);
    }
    push(Event::Button { view: v, down, button: b, x, y, flags });
    dirty(v);
}

extern "C" fn v_mouse_down(this: Id, _: Sel, e: Id) {
    let Some(v) = view_id(this) else { return };
    with(|s| {
        s.drag_event = Obj::retain(e);
        s.drag_view = Some(v);
    });
    let popup = slot(v, |s| s.kind == Kind::Popup).unwrap_or(false);
    if !popup {
        let w: Id = msg!(Id; this, "window");
        msg!(Bool; w, "makeFirstResponder:", this => Id);
    }
    button(this, e, true);
}
extern "C" fn v_button_down(this: Id, _: Sel, e: Id) {
    button(this, e, true);
}
extern "C" fn v_button_up(this: Id, _: Sel, e: Id) {
    button(this, e, false);
}

extern "C" fn v_moved(this: Id, _: Sel, e: Id) {
    let Some(v) = view_id(this) else { return };
    let (x, y) = pointer_at(this, e);
    slot(v, |s| s.st.pointer_inside = true);
    push(Event::Move { view: v, x, y });
    dirty(v);
}

extern "C" fn v_dragged(this: Id, sel: Sel, e: Id) {
    if let Some(v) = view_id(this) {
        with(|s| {
            s.drag_event = Obj::retain(e);
            s.drag_view = Some(v);
        });
    }
    v_moved(this, sel, e);
}

extern "C" fn v_exited(this: Id, _: Sel, _: Id) {
    let Some(v) = view_id(this) else { return };
    slot(v, |s| s.st.pointer_inside = false);
    push(Event::Exit { view: v });
    dirty(v);
}

extern "C" fn v_scroll(this: Id, _: Sel, e: Id) {
    let Some(v) = view_id(this) else { return };
    let (x, y) = pointer_at(this, e);
    let mut dx = msg!(f64; e, "scrollingDeltaX") as f32;
    let mut dy = msg!(f64; e, "scrollingDeltaY") as f32;
    if objc::is(msg!(Bool; e, "hasPreciseScrollingDeltas")) {
        dx /= 40.0;
        dy /= 40.0;
    }
    push(Event::Wheel { view: v, x, y, dx: -dx, dy });
    dirty(v);
}

fn gesture_begin(this: Id, v: ViewId, e: Id) {
    let (x, y) = pointer_at(this, e);
    let span = 100.0 * scale_of(this);
    slot(v, |s| {
        s.g = (x, y, span, 0.0);
        s.gesturing = true;
    });
    push(Event::Touch { view: v, id: 100, phase: 0, x: x - span * 0.5, y });
    push(Event::Touch { view: v, id: 101, phase: 0, x: x + span * 0.5, y });
}

fn gesture_points(v: ViewId, phase: u8) {
    let Some((cx, cy, span, angle)) = slot(v, |s| s.g) else { return };
    let (r, c, sn) = (span * 0.5, angle.cos(), angle.sin());
    push(Event::Touch { view: v, id: 100, phase, x: cx - r * c, y: cy + r * sn });
    push(Event::Touch { view: v, id: 101, phase, x: cx + r * c, y: cy - r * sn });
    dirty(v);
}

fn gesture_end(v: ViewId) {
    if slot(v, |s| std::mem::replace(&mut s.gesturing, false)).unwrap_or(false) {
        gesture_points(v, 2);
    }
}

extern "C" fn v_magnify(this: Id, _: Sel, e: Id) {
    let Some(v) = view_id(this) else { return };
    let phase: usize = msg!(usize; e, "phase");
    if phase & PHASE_BEGAN != 0 || !slot(v, |s| s.gesturing).unwrap_or(false) {
        gesture_begin(this, v, e);
    }
    let m = msg!(f64; e, "magnification") as f32;
    slot(v, |s| s.g.2 = (s.g.2 * (1.0 + m)).max(4.0));
    gesture_points(v, 1);
    if phase & (PHASE_ENDED | PHASE_CANCELLED) != 0 {
        gesture_end(v);
    }
}

extern "C" fn v_rotate(this: Id, _: Sel, e: Id) {
    let Some(v) = view_id(this) else { return };
    let phase: usize = msg!(usize; e, "phase");
    if phase & PHASE_BEGAN != 0 || !slot(v, |s| s.gesturing).unwrap_or(false) {
        gesture_begin(this, v, e);
    }
    let r = msg!(f32; e, "rotation");
    slot(v, |s| s.g.3 += r.to_radians());
    gesture_points(v, 1);
    if phase & (PHASE_ENDED | PHASE_CANCELLED) != 0 {
        gesture_end(v);
    }
}

extern "C" fn v_smart_magnify(this: Id, _: Sel, e: Id) {
    let Some(v) = view_id(this) else { return };
    let (x, y) = pointer_at(this, e);
    push(Event::DoubleClick { view: v, x, y });
    dirty(v);
}

extern "C" fn v_swipe_axis(_: Id, _: Sel, axis: isize) -> Bool {
    // NSEventGestureAxisHorizontal
    objc::yes(axis == 1)
}

extern "C" fn v_swipe(this: Id, _: Sel, e: Id) {
    let Some(v) = view_id(this) else { return };
    if msg!(f64; e, "deltaX") > 0.0 {
        push(Event::SwipeBack { view: v });
        dirty(v);
    }
}

// ---- keys ----

/// What a key types when no input method has it: Option's characters are text (å, ©),
/// Command and Control are shortcuts, and the function keys' private-use characters are
/// not text.
fn plain_text(e: Id) -> String {
    if flags_of(e) & (FLAG_COMMAND | FLAG_CONTROL) != 0 {
        return String::new();
    }
    objc::string_of(msg!(Id; e, "characters")).chars().filter(|&c| c >= ' ' && c != '\u{7f}' && !('\u{F700}'..='\u{F8FF}').contains(&c)).collect()
}

fn deliver_key(v: ViewId, e: Id, down: bool, text: String) {
    let ty: usize = msg!(usize; e, "type");
    // a modifier's flagsChanged event has no characters: AppKit raises on asking
    let bare = if ty == EVENT_FLAGS_CHANGED { String::new() } else { objc::string_of(msg!(Id; e, "charactersByApplyingModifiers:", 0usize => usize)) };
    let code: u16 = msg!(u16; e, "keyCode");
    let repeat = down && ty != EVENT_FLAGS_CHANGED && objc::is(msg!(Bool; e, "isARepeat"));
    push(Event::Key { view: v, down, code, bare, text, flags: flags_of(e), repeat });
    dirty(v);
}

extern "C" fn v_key_down(this: Id, _: Sel, e: Id) {
    let Some(v) = view_id(this) else { return };
    // Command and Control are shortcuts, never the input method's; nor is a key while
    // nothing edits
    let shortcut = flags_of(e) & (FLAG_COMMAND | FLAG_CONTROL) != 0;
    let editing = with(|s| s.ime.is_some());
    if editing && !shortcut {
        let had_marked = slot(v, |s| {
            s.in_key_down = true;
            s.key_used = false;
            !s.marked.is_empty()
        })
        .unwrap_or(false);
        let arr = objc::ns_array(&[e]);
        msg!((); this, "interpretKeyEvents:", arr => Id);
        let (used, marked) = slot(v, |s| {
            s.in_key_down = false;
            (s.key_used, !s.marked.is_empty())
        })
        .unwrap_or((false, false));
        // the input method composed with it: no key event
        if used || had_marked || marked {
            return;
        }
    }
    deliver_key(v, e, true, plain_text(e));
}

extern "C" fn v_key_up(this: Id, _: Sel, e: Id) {
    if let Some(v) = view_id(this) {
        deliver_key(v, e, false, String::new());
    }
}

extern "C" fn v_flags_changed(this: Id, _: Sel, e: Id) {
    let Some(v) = view_id(this) else { return };
    let code: u16 = msg!(u16; e, "keyCode");
    let bit = match code {
        0x38 | 0x3C => FLAG_SHIFT,
        0x3B | 0x3E => FLAG_CONTROL,
        0x3A | 0x3D => FLAG_OPTION,
        0x37 | 0x36 => FLAG_COMMAND,
        0x39 => FLAG_CAPS_LOCK,
        _ => return,
    };
    deliver_key(v, e, flags_of(e) & bit != 0, String::new());
}

// ---- NSTextInputClient ----

/// Where code point `cp` of `s` is in UTF-16 units, which is what an NSRange counts.
fn u16_at(s: &str, cp: i32) -> usize {
    s.chars().take(cp.max(0) as usize).map(char::len_utf16).sum()
}

extern "C" fn v_insert_text(this: Id, _: Sel, string: Id, _: NSRange) {
    let Some(v) = view_id(this) else { return };
    let s = objc::plain_string(string);
    let typed_through = slot(v, |sl| {
        let was_marked = !sl.marked.is_empty();
        sl.marked.clear();
        // a plain key typed straight through: keyDown delivers it, with its text
        let through = sl.in_key_down && !was_marked && s.encode_utf16().count() == 1;
        sl.key_used = !through;
        through
    })
    .unwrap_or(false);
    if typed_through || with(|st| st.ime.is_none()) {
        return;
    }
    push(Event::ImePreedit(String::new()));
    push(Event::ImeCommit(s));
    dirty(v);
}

extern "C" fn v_do_command(this: Id, _: Sel, _: Sel) {
    // not text: keyDown delivers the key itself (arrows, Return, Backspace...)
    if let Some(v) = view_id(this) {
        slot(v, |s| s.key_used = false);
    }
}

extern "C" fn v_set_marked(this: Id, _: Sel, string: Id, _: NSRange, _: NSRange) {
    let Some(v) = view_id(this) else { return };
    let s = objc::plain_string(string);
    slot(v, |sl| {
        sl.marked = s.clone();
        sl.key_used = true;
    });
    if with(|st| st.ime.is_some()) {
        push(Event::ImePreedit(s));
    }
    dirty(v);
}

extern "C" fn v_unmark(this: Id, _: Sel) {
    let Some(v) = view_id(this) else { return };
    let marked = slot(v, |s| std::mem::take(&mut s.marked)).unwrap_or_default();
    if with(|st| st.ime.is_some()) {
        if !marked.is_empty() {
            push(Event::ImeCommit(marked));
        }
        push(Event::ImePreedit(String::new()));
    }
    dirty(v);
}

extern "C" fn v_selected_range(_: Id, _: Sel) -> NSRange {
    with(|s| {
        let Some(e) = &s.ime else { return NSRange { location: objc::NOT_FOUND, length: 0 } };
        let (a, b) = (e.sel_start.min(e.sel_end), e.sel_start.max(e.sel_end));
        if a == b {
            return NSRange { location: u16_at(&e.text, e.cursor), length: 0 };
        }
        let (ua, ub) = (u16_at(&e.text, a), u16_at(&e.text, b));
        NSRange { location: ua, length: ub - ua }
    })
}

extern "C" fn v_marked_range(this: Id, _: Sel) -> NSRange {
    let marked = view_id(this).and_then(|v| slot(v, |s| s.marked.encode_utf16().count())).unwrap_or(0);
    with(|s| match &s.ime {
        Some(e) if marked > 0 => NSRange { location: u16_at(&e.text, e.cursor), length: marked },
        _ => NSRange { location: objc::NOT_FOUND, length: 0 },
    })
}

extern "C" fn v_has_marked(this: Id, _: Sel) -> Bool {
    objc::yes(view_id(this).and_then(|v| slot(v, |s| !s.marked.is_empty())).unwrap_or(false))
}

extern "C" fn v_attributed_sub(_: Id, _: Sel, range: NSRange, actual: *mut NSRange) -> Id {
    let Some(text) = with(|s| s.ime.as_ref().map(|e| e.text.clone())) else { return null_mut() };
    let units: Vec<u16> = text.encode_utf16().collect();
    if range.location >= units.len() {
        return null_mut();
    }
    let end = (range.location + range.length).min(units.len());
    if !actual.is_null() {
        unsafe { actual.write(NSRange { location: range.location, length: end - range.location }) };
    }
    let sub = String::from_utf16_lossy(&units[range.location..end]);
    let a: Id = msg!(Id; objc::class(c"NSAttributedString"), "alloc");
    let s: Id = msg!(Id; a, "initWithString:", objc::ns_string(&sub) => Id);
    objc::autorelease(s)
}

extern "C" fn v_valid_attrs(_: Id, _: Sel) -> Id {
    objc::ns_array(&[])
}

/// The caret in screen coordinates: where the candidate window and the accent popup go.
extern "C" fn v_first_rect(this: Id, _: Sel, range: NSRange, actual: *mut NSRange) -> NSRect {
    if !actual.is_null() {
        unsafe { actual.write(range) };
    }
    let k = scale_of(this).max(0.1);
    let caret = with(|s| s.ime.as_ref().map(|e| e.caret));
    let r = caret.map_or(NSRect::new(0.0, 0.0, 1.0, 16.0), |c| NSRect::new(f64::from(c.0 / k), f64::from(c.1 / k), 1.0, f64::from((c.3 / k).max(1.0))));
    let inw = objc::msg_rect_rect_id(this, sel!("convertRect:toView:"), r, null_mut());
    let w: Id = msg!(Id; this, "window");
    objc::msg_rect_rect(w, sel!("convertRectToScreen:"), inw)
}

extern "C" fn v_char_index(_: Id, _: Sel, _: NSPoint) -> usize {
    objc::NOT_FOUND
}

// ---- drags from other apps ----

fn drag_point(this: Id, info: Id) -> (f32, f32) {
    let loc = msg!(NSPoint; info, "draggingLocation");
    let p = msg!(NSPoint; this, "convertPoint:fromView:", loc => NSPoint, null_mut() => Id);
    let k = scale_of(this);
    (p.x as f32 * k, p.y as f32 * k)
}

fn drag_verdict() -> usize {
    if with(|s| s.drag_verdict) { DRAG_COPY } else { DRAG_NONE }
}

extern "C" fn v_drag_entered(this: Id, _: Sel, info: Id) -> usize {
    if let Some(v) = view_id(this) {
        let (x, y) = drag_point(this, info);
        push(Event::DragOver { view: v, x, y });
    }
    drag_verdict()
}

extern "C" fn v_drag_updated(this: Id, sel: Sel, info: Id) -> usize {
    v_drag_entered(this, sel, info)
}

extern "C" fn v_drag_exited(this: Id, _: Sel, _: Id) {
    if let Some(v) = view_id(this) {
        push(Event::DragExit { view: v });
    }
}

extern "C" fn v_perform_drag(this: Id, _: Sel, info: Id) -> Bool {
    let Some(v) = view_id(this) else { return NO };
    let (x, y) = drag_point(this, info);
    let pb: Id = msg!(Id; info, "draggingPasteboard");
    let files = super::pasteboard::file_paths(pb);
    let text = if files.is_empty() { super::pasteboard::string(pb, PB_STRING).unwrap_or_default() } else { String::new() };
    let took = with(|s| s.drag_verdict);
    push(Event::Drop { view: v, x, y, files, text });
    objc::yes(took)
}

// ---- drags out ----

extern "C" fn v_drag_source_mask(_: Id, _: Sel, _: Id, _: isize) -> usize {
    DRAG_COPY
}

extern "C" fn v_drag_ended(_: Id, _: Sel, _: Id, _: NSPoint, op: usize) {
    let pending = with(|s| std::mem::replace(&mut s.drag_out_pending, false));
    if pending {
        push(Event::DragOutEnded { taken: op != DRAG_NONE });
    }
}

/// An Automatic drag of ours going out, from the last press or drag of the mouse: `items`
/// as one pasteboard item (by UTI), each URL an item of its own, so Finder takes a file
/// URL as the file. False when there is no press to start it from.
pub fn drag_out(items: &[(String, Vec<u8>)], urls: &[String]) -> bool {
    let _pool = objc::Pool::new();
    let Some((v, e)) = with(|s| s.drag_view.map(|v| (v, s.drag_event.clone()))) else { return false };
    let view = view_of(v);
    if view.is_null() || e.is_null() {
        return false;
    }
    let loc = msg!(NSPoint; e.id(), "locationInWindow");
    let at = msg!(NSPoint; view, "convertPoint:fromView:", loc => NSPoint, null_mut() => Id);
    let frame = NSRect::new(at.x - 16.0, at.y - 16.0, 32.0, 32.0);
    let mut drag_items = Vec::new();
    let mut types = Vec::new();
    if !items.is_empty() {
        let pi = objc::new_object(c"NSPasteboardItem");
        for (uti, data) in items {
            let t = objc::ns_string(uti);
            if uti == PB_STRING {
                msg!(Bool; pi.id(), "setString:forType:", objc::ns_string(&String::from_utf8_lossy(data)) => Id, t => Id);
            } else {
                let d: Id = msg!(Id; objc::class(c"NSData"), "dataWithBytes:length:", data.as_ptr().cast::<c_void>() => *const c_void, data.len() => usize);
                msg!(Bool; pi.id(), "setData:forType:", d => Id, t => Id);
            }
            types.push(t);
        }
        let a: Id = msg!(Id; objc::class(c"NSDraggingItem"), "alloc");
        let di: Id = msg!(Id; a, "initWithPasteboardWriter:", pi.id() => Id);
        msg!((); di, "setDraggingFrame:contents:", frame => NSRect, null_mut() => Id);
        drag_items.push(objc::autorelease(di));
    }
    for u in urls {
        let url: Id = msg!(Id; objc::class(c"NSURL"), "URLWithString:", objc::ns_string(u) => Id);
        if url.is_null() {
            continue;
        }
        let a: Id = msg!(Id; objc::class(c"NSDraggingItem"), "alloc");
        let di: Id = msg!(Id; a, "initWithPasteboardWriter:", url => Id);
        msg!((); di, "setDraggingFrame:contents:", frame => NSRect, null_mut() => Id);
        drag_items.push(objc::autorelease(di));
        let file = objc::is(msg!(Bool; url, "isFileURL"));
        types.push(objc::ns_string(if file { PB_FILE_URL } else { PB_URL }));
    }
    if drag_items.is_empty() {
        return false;
    }
    // our own windows take what it carries, so it lands on our DropAreas too
    for id in views() {
        if slot(id, |s| s.kind == Kind::Popup).unwrap_or(true) {
            continue;
        }
        let dv = view_of(id);
        let reg: Id = msg!(Id; dv, "registeredDraggedTypes");
        let mut all = objc::array_items(reg);
        for &t in &types {
            if !all.iter().any(|&x| objc::is(msg!(Bool; x, "isEqualToString:", t => Id))) {
                all.push(t);
            }
        }
        msg!((); dv, "registerForDraggedTypes:", objc::ns_array(&all) => Id);
    }
    with(|s| s.drag_out_pending = true);
    let arr = objc::ns_array(&drag_items);
    let session: Id = msg!(Id; view, "beginDraggingSessionWithItems:event:source:", arr => Id, e.id() => Id, view => Id);
    if session.is_null() {
        with(|s| s.drag_out_pending = false);
        return false;
    }
    msg!((); session, "setAnimatesToStartingPositionsOnCancelOrFail:", NO => Bool);
    true
}

/// Whether the drag over a view would be taken (answered at the next draggingUpdated:).
pub fn set_drag_verdict(accept: bool) {
    with(|s| s.drag_verdict = accept);
}

// ---- the window delegate ----

extern "C" fn d_should_close(this: Id, _: Sel, _: Id) -> Bool {
    if let Some(v) = delegate_view(this) {
        slot(v, |s| s.st.close_requested = true);
        dirty(v);
    }
    // the host (or the Window element's onClosing) decides, and closes it itself
    NO
}

extern "C" fn d_became_key(this: Id, _: Sel, n: Id) {
    let Some(v) = delegate_view(this) else { return };
    slot(v, |s| s.st.active = true);
    let w: Id = msg!(Id; n, "object");
    keep_owned_above(w);
    // again once the click that made it key is handled: AppKit orders it front after this
    cf::main_async(keep_owned_above_later, w as usize);
    dirty(v);
}

extern "C" fn keep_owned_above_later(w: *mut c_void) {
    if views().iter().any(|&v| window_of(v) == w) {
        keep_owned_above(w);
    }
}

extern "C" fn d_resigned_key(this: Id, _: Sel, _: Id) {
    let Some(v) = delegate_view(this) else { return };
    let main = slot(v, |s| {
        s.st.active = false;
        s.kind == Kind::Main
    })
    .unwrap_or(false);
    if main {
        push(Event::DismissPopups);
    }
    dirty(v);
}

extern "C" fn d_miniaturized(this: Id, _: Sel, _: Id) {
    if let Some(v) = delegate_view(this) {
        slot(v, |s| s.st.suspended = true);
        dirty(v);
    }
}

extern "C" fn d_deminiaturized(this: Id, _: Sel, _: Id) {
    if let Some(v) = delegate_view(this) {
        slot(v, |s| s.st.suspended = false);
        dirty(v);
    }
}

extern "C" fn d_entered_full(this: Id, _: Sel, _: Id) {
    if let Some(v) = delegate_view(this) {
        slot(v, |s| {
            s.st.fullscreen = true;
            s.st.resized = true;
        });
        dirty(v);
    }
}

extern "C" fn d_exited_full(this: Id, _: Sel, _: Id) {
    if let Some(v) = delegate_view(this) {
        slot(v, |s| {
            s.st.fullscreen = false;
            s.st.resized = true;
        });
        dirty(v);
    }
}

extern "C" fn d_moved(this: Id, _: Sel, n: Id) {
    let Some(v) = delegate_view(this) else { return };
    let main = slot(v, |s| s.kind == Kind::Main).unwrap_or(false);
    if main {
        push(Event::DismissPopups);
    } else {
        note_position(v, msg!(Id; n, "object"));
        // a bar AppKit moved: put back where its dock put it, after this move is done with
        if slot(v, |s| s.bar.is_some()).unwrap_or(false) {
            cf::main_async(keep_docked_later, v.0 as usize);
        }
    }
    slot(v, |s| {
        s.st.resized = true;
        s.st.moved = true;
    });
    dirty(v);
}

extern "C" fn d_resized(this: Id, _: Sel, n: Id) {
    let Some(v) = delegate_view(this) else { return };
    let w: Id = msg!(Id; n, "object");
    let zoomed = objc::is(msg!(Bool; w, "isZoomed"));
    let main = slot(v, |s| {
        s.st.maximised = zoomed;
        s.kind == Kind::Main
    })
    .unwrap_or(true);
    if !main {
        // resized from the top or the left: the top-left corner moved
        note_position(v, w);
    }
    let view = view_of(v);
    update_size(view);
    // A step of a live resize, drawn before AppKit commits the window's new size: left to the
    // loop, the window was shown at the new size with the last frame stretched over it.
    if !view.is_null() && objc::is(msg!(Bool; view, "inLiveResize")) {
        RESIZE_FRAME.set(true);
        loop_turn();
        RESIZE_FRAME.set(false);
    }
}

/// A drag of the window's edge, which no view is told of: its menus close, as on Windows
/// (WM_ENTERSIZEMOVE).
extern "C" fn d_will_start_live_resize(this: Id, _: Sel, _: Id) {
    push_event(Event::DismissPopups);
    if let Some(v) = delegate_view(this) {
        dirty(v);
    }
}

/// Whether a press is on the frame of a window of ours: its title bar, not a view of ours.
pub(crate) fn on_title_bar(e: Id) -> bool {
    let w: Id = msg!(Id; e, "window");
    if w.is_null() || !with(|s| s.slots.iter().flatten().any(|x| x.window.id() == w && matches!(x.kind, Kind::Main | Kind::Child))) {
        return false;
    }
    let content: Id = msg!(Id; w, "contentView");
    let frame: Id = if content.is_null() { null_mut() } else { msg!(Id; content, "superview") };
    if frame.is_null() {
        return false;
    }
    let at = msg!(NSPoint; e, "locationInWindow");
    let hit: Id = msg!(Id; frame, "hitTest:", at => NSPoint);
    hit.is_null() || !objc::is(msg!(Bool; hit, "isKindOfClass:", classes().view => Id))
}

extern "C" fn d_backing(this: Id, _: Sel, _: Id) {
    if let Some(v) = delegate_view(this) {
        update_size(view_of(v));
    }
}

extern "C" fn d_screen(this: Id, _: Sel, _: Id) {
    if let Some(v) = delegate_view(this) {
        update_size(view_of(v));
        push(Event::Screens);
    }
}

extern "C" fn d_occlusion(this: Id, _: Sel, n: Id) {
    let Some(v) = delegate_view(this) else { return };
    let w: Id = msg!(Id; n, "object");
    let visible = msg!(usize; w, "occlusionState") & OCCLUSION_VISIBLE != 0;
    let mini = objc::is(msg!(Bool; w, "isMiniaturized"));
    if !mini {
        slot(v, |s| s.st.suspended = !visible);
    }
    dirty(v);
}

// ---- making windows ----

/// The main screen's height: points from its top-left -> Cocoa's bottom-left space.
pub fn primary_height() -> f64 {
    let screens: Id = msg!(Id; objc::class(c"NSScreen"), "screens");
    let all = objc::array_items(screens);
    all.first().map_or(0.0, |&s| objc::msg_rect(s, sel!("frame")).size.h)
}

/// Where a child window is: its content's top-left on the desktop, in the main window's px.
fn note_position(v: ViewId, w: Id) {
    if w.is_null() {
        return;
    }
    let frame = objc::msg_rect(w, sel!("frame"));
    let cr = objc::msg_rect_rect(w, sel!("contentRectForFrameRect:"), frame);
    let main = main_window();
    let k = if main.is_null() { 1.0 } else { msg!(f64; main, "backingScaleFactor") };
    let top = primary_height();
    slot(v, |s| {
        s.st.x = (cr.origin.x * k).round() as i32;
        s.st.y = ((top - (cr.origin.y + cr.size.h)) * k).round() as i32;
        s.st.has_pos = true;
    });
}

/// A window that came to the front takes the Windows that belong to it along above it.
fn keep_owned_above(owner: Id) {
    if owner.is_null() {
        return;
    }
    let kids: Vec<Id> = with(|s| s.slots.iter().flatten().filter(|x| x.kind == Kind::Child && x.above == owner).map(|x| x.window.id()).collect());
    for w in kids {
        if objc::is(msg!(Bool; w, "isVisible")) && !objc::is(msg!(Bool; w, "isMiniaturized")) {
            let n: isize = msg!(isize; owner, "windowNumber");
            msg!((); w, "orderWindow:relativeTo:", WINDOW_ABOVE => isize, n => isize);
            keep_owned_above(w);
        }
    }
}

fn new_slot(kind: Kind, window: Obj, view: Obj, delegate: Obj, metal: Id) -> ViewId {
    with(|s| {
        let sl = Slot {
            kind,
            window,
            view,
            delegate,
            tracking: Obj::NONE,
            gl: Obj::NONE,
            gl_resized: false,
            metal,
            st: ViewState { scale: 1.0, ..ViewState::default() },
            above: null_mut(),
            owner: null_mut(),
            content: (0.0, 0.0, 0.0, 0.0),
            passive: false,
            marked: String::new(),
            in_key_down: false,
            key_used: false,
            ctrl_right: false,
            gesturing: false,
            g: (0.0, 0.0, 0.0, 0.0),
            bar: None,
        };
        // slot 0 is the main window's, kept free when there is none (the preview's world,
        // whose main window is its shell's)
        if s.slots.is_empty() && kind != Kind::Main {
            s.slots.push(None);
        }
        if let Some(i) = s.slots.iter().position(Option::is_none).filter(|&i| i > 0 || kind == Kind::Main) {
            s.slots[i] = Some(sl);
            ViewId(i as u32)
        } else {
            s.slots.push(Some(sl));
            ViewId(s.slots.len() as u32 - 1)
        }
    })
}

/// The view, its slot set, its layer a CAMetalLayer for Metal.
fn make_view(surface: Surface, popup: bool) -> (Obj, Id) {
    let c = classes();
    let a: Id = msg!(Id; c.view, "alloc");
    let v: Id = msg!(Id; a, "initWithFrame:", NSRect::new(0.0, 0.0, 100.0, 100.0) => NSRect);
    msg!((); v, "setAutoresizingMask:", VIEW_WIDTH_SIZABLE | VIEW_HEIGHT_SIZABLE => usize);
    let mut layer = null_mut();
    if surface == Surface::Metal {
        MAKING_METAL.set((true, popup));
        MADE_LAYER.set(null_mut());
        msg!((); v, "setWantsLayer:", YES => Bool);
        let _: Id = msg!(Id; v, "layer");
        MAKING_METAL.set((false, false));
        layer = MADE_LAYER.replace(null_mut());
    }
    msg!((); v, "setLayerContentsRedrawPolicy:", REDRAW_DURING_VIEW_RESIZE => isize);
    // A frame of another size than the view (none could be drawn for a resize) is not
    // stretched to it: NSViewLayerContentsPlacementTopLeft.
    msg!((); v, "setLayerContentsPlacement:", 11isize => isize);
    if !popup {
        let types = objc::ns_array(&[objc::ns_string(PB_FILE_URL), objc::ns_string(PB_STRING)]);
        msg!((); v, "registerForDraggedTypes:", types => Id);
    }
    (Obj(v), layer)
}

fn bind(v: ViewId) {
    let c = classes();
    let Some((w, view, d)) = slot(v, |s| (s.window.id(), s.view.id(), s.delegate.id())) else { return };
    objc::slot_set(view, c.view_slot, v.0 as usize + 1);
    if !d.is_null() {
        objc::slot_set(d, c.delegate_slot, v.0 as usize + 1);
    }
    objc::slot_set(w, window_slot_of(&c, w), v.0 as usize + 1);
    msg!((); w, "setContentView:", view => Id);
    if !d.is_null() {
        msg!((); w, "setDelegate:", d => Id);
    }
}

fn new_window(class: Class, content: NSRect, style: usize) -> Id {
    let a: Id = msg!(Id; class, "alloc");
    let w: Id = msg!(Id; a, "initWithContentRect:styleMask:backing:defer:", content => NSRect, style => usize, BACKING_BUFFERED => usize, NO => Bool);
    if !w.is_null() {
        msg!((); w, "setReleasedWhenClosed:", NO => Bool);
        msg!((); w, "setAcceptsMouseMovedEvents:", YES => Bool);
        msg!((); w, "setTabbingMode:", TABBING_DISALLOWED => isize);
    }
    w
}

fn new_delegate() -> Obj {
    let a: Id = msg!(Id; classes().delegate, "alloc");
    Obj(msg!(Id; a, "init"))
}

fn set_frame(w: Id, f: NSRect) {
    msg!((); w, "setFrame:display:", f => NSRect, YES => Bool);
}

/// The main window and its view (not shown until [`show`]). None when AppKit made none.
pub fn open_main(spec: &WindowSpec) -> Option<ViewId> {
    let _pool = objc::Pool::new();
    let mut style = STYLE_TITLED | STYLE_CLOSABLE | STYLE_MINIATURIZABLE | STYLE_RESIZABLE;
    if spec.transparent_titlebar {
        style |= STYLE_FULL_SIZE_CONTENT;
    }
    let w = new_window(classes().window, NSRect::new(0.0, 0.0, f64::from(spec.width), f64::from(spec.height)), style);
    if w.is_null() {
        return None;
    }
    msg!((); w, "setTitle:", objc::ns_string(&spec.title) => Id);
    msg!((); w, "setCollectionBehavior:", COLLECTION_FULL_SCREEN_PRIMARY => usize);
    if spec.transparent_titlebar {
        msg!((); w, "setTitlebarAppearsTransparent:", YES => Bool);
        msg!((); w, "setTitleVisibility:", 1isize => isize);
    }
    if spec.min_w > 0 && spec.min_h > 0 {
        msg!((); w, "setContentMinSize:", NSSize { w: f64::from(spec.min_w), h: f64::from(spec.min_h) } => NSSize);
    }
    match spec.placed {
        Some((x, y)) => {
            let f = NSRect::new(f64::from(x), primary_height() - f64::from(y) - f64::from(spec.height), f64::from(spec.width), f64::from(spec.height));
            let fr = objc::msg_rect_rect(w, sel!("frameRectForContentRect:"), f);
            msg!((); w, "setFrame:display:", fr => NSRect, NO => Bool);
        }
        None => msg!((); w, "center"),
    }
    let (view, metal) = make_view(spec.surface, false);
    if spec.surface == Surface::Metal && metal.is_null() {
        msg!((); w, "close");
        objc::release(w);
        return None;
    }
    if !metal.is_null() {
        // The main window's frames are shown latest-wins (DIL's, 2026-12-14): the display link
        // paces its animation, and a frame drawn early for input replaces the one queued before
        // it rather than queueing behind it -- in order it was shown a refresh later anyway. The
        // other windows keep vsync.
        msg!((); metal, "setDisplaySyncEnabled:", NO => Bool);
    }
    let v = new_slot(Kind::Main, Obj(w), view, new_delegate(), metal);
    bind(v);
    msg!(Bool; w, "makeFirstResponder:", view_of(v) => Id);
    if spec.surface == Surface::Gl && !make_gl(v) {
        return None;
    }
    update_size(view_of(v));
    if spec.maximised {
        msg!((); w, "zoom:", null_mut() => Id);
    }
    slot(v, |s| s.st.active = false);
    Some(v)
}

/// The main window: this copy's own, else AppKit's main window (the preview's world, whose
/// main window is its shell's).
fn main_window() -> Id {
    let w = window_of(ViewId::MAIN);
    if !w.is_null() {
        return w;
    }
    let app = msg!(Id; objc::class(c"NSApplication"), "sharedApplication");
    let m: Id = msg!(Id; app, "mainWindow");
    if !m.is_null() {
        return m;
    }
    let k: Id = msg!(Id; app, "keyWindow");
    if !k.is_null() {
        return k;
    }
    // not shown (a shot): the process's first window, the shell's
    objc::array_items(msg!(Id; app, "windows")).first().copied().unwrap_or(null_mut())
}

/// The window it is kept above / centred over.
fn owner_window(owner: Option<ViewId>) -> Id {
    owner.map(window_of).filter(|w| !w.is_null()).unwrap_or_else(main_window)
}

/// A Window element's window. None when it could not be made.
pub fn create_child(spec: &ChildSpec, surface: Surface) -> Option<ViewId> {
    let _pool = objc::Pool::new();
    let mut style = STYLE_TITLED | STYLE_CLOSABLE | STYLE_RESIZABLE;
    if !spec.dialog && !spec.tool {
        style |= STYLE_MINIATURIZABLE;
    }
    if spec.frameless {
        style = STYLE_BORDERLESS | STYLE_RESIZABLE;
    }
    let (cw, ch) = (f64::from(spec.width), f64::from(spec.height));
    if spec.appbar {
        return create_bar(spec, surface);
    }
    let w = new_window(classes().window, NSRect::new(0.0, 0.0, cw, ch), style);
    if w.is_null() {
        return None;
    }
    msg!((); w, "setTitle:", objc::ns_string(&spec.title) => Id);
    if spec.stay_on_top {
        msg!((); w, "setLevel:", LEVEL_FLOATING => isize);
    }
    let above = if spec.independent { null_mut() } else { owner_window(spec.owner) };
    match spec.placed {
        Some((x, y)) => {
            let f = NSRect::new(f64::from(x), primary_height() - f64::from(y) - ch, cw, ch);
            let fr = objc::msg_rect_rect(w, sel!("frameRectForContentRect:"), f);
            msg!((); w, "setFrame:display:", fr => NSRect, NO => Bool);
        }
        None if spec.independent => msg!((); w, "center"),
        None => {
            // centred over the window it belongs to, kept on that one's screen
            let o = owner_window(spec.owner);
            let of = objc::msg_rect(o, sel!("frame"));
            let mut f = objc::msg_rect(w, sel!("frame"));
            f.origin.x = of.origin.x + (of.size.w - f.size.w) / 2.0;
            f.origin.y = of.origin.y + (of.size.h - f.size.h) / 2.0;
            let mut scr: Id = msg!(Id; o, "screen");
            if scr.is_null() {
                scr = msg!(Id; objc::class(c"NSScreen"), "mainScreen");
            }
            if !scr.is_null() {
                let vf = objc::msg_rect(scr, sel!("visibleFrame"));
                f.origin.x = vf.origin.x.max(f.origin.x.min(vf.max_x() - f.size.w));
                f.origin.y = vf.origin.y.max(f.origin.y.min(vf.max_y() - f.size.h));
            }
            msg!((); w, "setFrame:display:", f => NSRect, NO => Bool);
        }
    }
    let (view, metal) = make_view(surface, false);
    let v = new_slot(Kind::Child, Obj(w), view, new_delegate(), metal);
    slot(v, |s| s.above = above);
    bind(v);
    note_position(v, w);
    if surface == Surface::Gl && !make_gl(v) {
        destroy(v);
        return None;
    }
    update_size(view_of(v));
    Some(v)
}

/// A popup's frame (owner's px) -> the screen, in points.
fn popup_rect(spec: &PopupSpec) -> NSRect {
    let o = owner_window(spec.owner);
    let ov: Id = msg!(Id; o, "contentView");
    let k = msg!(f64; o, "backingScaleFactor").max(0.1);
    let r = NSRect::new(f64::from(spec.x) / k, f64::from(spec.y) / k, f64::from(spec.w) / k, f64::from(spec.h) / k);
    let r = objc::msg_rect_rect_id(ov, sel!("convertRect:toView:"), r, null_mut());
    objc::msg_rect_rect(o, sel!("convertRectToScreen:"), r)
}

/// A popup's window (a menu, a combo box's list, a tooltip): a non-activating panel, a
/// child window of its owner's, with AppKit's shadow round it.
pub fn create_popup(spec: &PopupSpec, surface: Surface) -> Option<ViewId> {
    let _pool = objc::Pool::new();
    let r = popup_rect(spec);
    let w = new_window(classes().panel, r, STYLE_BORDERLESS | STYLE_NONACTIVATING_PANEL);
    if w.is_null() {
        return None;
    }
    msg!((); w, "setHidesOnDeactivate:", NO => Bool);
    msg!((); w, "setBecomesKeyOnlyIfNeeded:", YES => Bool);
    msg!((); w, "setFloatingPanel:", NO => Bool);
    msg!((); w, "setOpaque:", NO => Bool);
    msg!((); w, "setBackgroundColor:", msg!(Id; objc::class(c"NSColor"), "clearColor") => Id);
    msg!((); w, "setHasShadow:", YES => Bool);
    msg!((); w, "setIgnoresMouseEvents:", objc::yes(spec.passive) => Bool);
    msg!((); w, "setLevel:", LEVEL_POPUP_MENU => isize);
    let (view, metal) = make_view(surface, true);
    let v = new_slot(Kind::Popup, Obj(w), view, Obj::NONE, metal);
    let owner = owner_window(spec.owner);
    slot(v, |s| {
        s.owner = owner;
        s.passive = spec.passive;
        s.content = (spec.pad, spec.pad, spec.w - 2.0 * spec.pad, spec.h - 2.0 * spec.pad);
    });
    bind(v);
    if surface == Surface::Gl && !make_gl(v) {
        destroy(v);
        return None;
    }
    msg!((); owner, "addChildWindow:ordered:", w => Id, WINDOW_ABOVE => isize);
    update_size(view_of(v));
    Some(v)
}

/// A popup moved or resized: its window follows.
pub fn place_popup(v: ViewId, spec: &PopupSpec) {
    let _pool = objc::Pool::new();
    slot(v, |s| {
        s.passive = spec.passive;
        s.content = (spec.pad, spec.pad, spec.w - 2.0 * spec.pad, spec.h - 2.0 * spec.pad);
    });
    let w = window_of(v);
    if w.is_null() {
        return;
    }
    let r = popup_rect(spec);
    let f = objc::msg_rect(w, sel!("frame"));
    let far = |a: f64, b: f64| (a - b).abs() > 0.25;
    if far(f.origin.x, r.origin.x) || far(f.origin.y, r.origin.y) || far(f.size.w, r.size.w) || far(f.size.h, r.size.h) {
        msg!((); w, "setFrame:display:", r => NSRect, NO => Bool);
    }
}

/// The window goes, with its view and context.
pub fn destroy(v: ViewId) {
    let Some(sl) = with(|s| s.slots.get_mut(v.0 as usize).and_then(Option::take)) else { return };
    with(|s| {
        if s.drag_view == Some(v) {
            s.drag_view = None;
            s.drag_event = Obj::NONE;
        }
    });
    let w = sl.window.id();
    if !sl.owner.is_null() {
        msg!((); sl.owner, "removeChildWindow:", w => Id);
    }
    objc::slot_set(sl.view.id(), classes().view_slot, 0);
    if !sl.delegate.is_null() {
        objc::slot_set(sl.delegate.id(), classes().delegate_slot, 0);
    }
    msg!((); w, "setDelegate:", null_mut() => Id);
    if !sl.gl.is_null() {
        msg!((); sl.gl.id(), "clearDrawable");
    }
    msg!((); w, "orderOut:", null_mut() => Id);
    msg!((); w, "close");
    drop(sl);
}

// ---- what a window does ----

pub fn set_title(v: ViewId, title: &str) {
    let w = window_of(v);
    if !w.is_null() {
        let _pool = objc::Pool::new();
        msg!((); w, "setTitle:", objc::ns_string(title) => Id);
    }
}

pub fn is_fullscreen(v: ViewId) -> bool {
    let w = window_of(v);
    !w.is_null() && msg!(usize; w, "styleMask") & STYLE_FULL_SCREEN != 0
}

pub fn set_fullscreen(v: ViewId, on: bool) {
    let w = window_of(v);
    if !w.is_null() && is_fullscreen(v) != on {
        msg!((); w, "toggleFullScreen:", null_mut() => Id);
    }
}

pub fn set_zoomed(v: ViewId, on: bool) {
    let w = window_of(v);
    if !w.is_null() && objc::is(msg!(Bool; w, "isZoomed")) != on {
        msg!((); w, "zoom:", null_mut() => Id);
    }
}

pub fn miniaturize(v: ViewId) {
    let w = window_of(v);
    if !w.is_null() {
        msg!((); w, "miniaturize:", null_mut() => Id);
    }
}

/// Shown and made key; the main one brings the app forward too.
pub fn show(v: ViewId) {
    let w = window_of(v);
    if w.is_null() {
        return;
    }
    let popup = slot(v, |s| s.kind == Kind::Popup).unwrap_or(false);
    if popup {
        msg!((); w, "orderFront:", null_mut() => Id);
        return;
    }
    if let Some(b) = slot(v, |s| {
        if let Some(b) = s.bar.as_mut() {
            b.shown = true;
        }
        s.bar
    })
    .flatten()
    {
        if !b.aside {
            msg!((); w, "orderFront:", null_mut() => Id);
        }
        keep_docked(v);
        return;
    }
    msg!((); w, "makeKeyAndOrderFront:", null_mut() => Id);
    if v == ViewId::MAIN {
        activate_app();
    }
}

/// Brought to the front (an app in the background with it).
pub fn raise(v: ViewId) {
    let w = window_of(v);
    if w.is_null() {
        return;
    }
    if let Some(b) = slot(v, |s| s.bar).flatten() {
        if !b.aside {
            msg!((); w, "orderFront:", null_mut() => Id);
        }
        return;
    }
    let app = msg!(Id; objc::class(c"NSApplication"), "sharedApplication");
    if !objc::is(msg!(Bool; app, "isActive")) {
        activate_app();
    }
    msg!((); w, "makeKeyAndOrderFront:", null_mut() => Id);
}

// ---- AppBarWindow (DIL's dil_desktop_cocoa.mm, the Mac) ----
//
// The Mac has no AppBar: nothing gives a strip of a screen up to a bar, so a bar only lies
// along its edge, over the windows of apps. A full-screen app is one whose window in front
// covers the screen; a Space of its own (native full screen) has no bar on it unless
// hideForFullScreen is off.

const LEVEL_STATUS: isize = 25;
const BEHAVIOR_ALL_SPACES: usize = 1;
const BEHAVIOR_STATIONARY: usize = 1 << 4;
const BEHAVIOR_IGNORES_CYCLE: usize = 1 << 6;
const BEHAVIOR_FULL_SCREEN_AUXILIARY: usize = 1 << 8;

/// A bar's window: a borderless non-activating panel, so a click on the bar leaves the
/// app the person is in active (as Windows' taskbar does), and the key window only when
/// the bar takes the keyboard. On every Space, out of Exposé and the window cycle, over the
/// windows of apps (and their floating panels) but under menus. Docked by [`dock`].
fn create_bar(spec: &ChildSpec, surface: Surface) -> Option<ViewId> {
    let content = NSRect::new(0.0, 0.0, f64::from(spec.width), f64::from(spec.height));
    let w = new_window(classes().bar, content, STYLE_BORDERLESS | STYLE_NONACTIVATING_PANEL);
    if w.is_null() {
        return None;
    }
    msg!((); w, "setTitle:", objc::ns_string(&spec.title) => Id);
    msg!((); w, "setFloatingPanel:", YES => Bool);
    msg!((); w, "setHidesOnDeactivate:", NO => Bool);
    msg!((); w, "setBecomesKeyOnlyIfNeeded:", YES => Bool);
    msg!((); w, "setWorksWhenModal:", YES => Bool);
    msg!((); w, "setHasShadow:", NO => Bool);
    msg!((); w, "setLevel:", LEVEL_STATUS => isize);
    msg!((); w, "setCollectionBehavior:", BEHAVIOR_ALL_SPACES | BEHAVIOR_STATIONARY | BEHAVIOR_IGNORES_CYCLE => usize);
    let (view, metal) = make_view(surface, false);
    let v = new_slot(Kind::Child, Obj(w), view, new_delegate(), metal);
    slot(v, |s| s.bar = Some(Bar { takes_focus: spec.appbar_takes_focus, ..Bar::default() }));
    bind(v);
    note_position(v, w);
    if surface == Surface::Gl && !make_gl(v) {
        destroy(v);
        return None;
    }
    update_size(view_of(v));
    install_bar_watch();
    Some(v)
}

/// A docked bar that AppKit moved, put back where its dock put it.
fn keep_docked(v: ViewId) {
    let Some(Some(b)) = slot(v, |s| s.bar) else { return };
    let w = window_of(v);
    if w.is_null() || b.rect.size.w <= 0.0 {
        return;
    }
    let f = objc::msg_rect(w, sel!("frame"));
    if (f.origin.x, f.origin.y, f.size.w, f.size.h) != (b.rect.origin.x, b.rect.origin.y, b.rect.size.w, b.rect.size.h) {
        msg!((); w, "setFrame:display:", b.rect => NSRect, YES => Bool);
    }
}

extern "C" fn keep_docked_later(ctx: *mut c_void) {
    keep_docked(ViewId(ctx as usize as u32));
}

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGWindowListCopyWindowInfo(option: u32, relative_to: u32) -> cf::CFArrayRef;
    fn CGRectMakeWithDictionaryRepresentation(d: cf::CFDictionaryRef, r: *mut NSRect) -> u8;
    static kCGWindowLayer: cf::CFStringRef;
    static kCGWindowOwnerPID: cf::CFStringRef;
    static kCGWindowBounds: cf::CFStringRef;
}

/// Whether the window in front on `screen` -- the first of an app's ordinary level, not
/// ours -- covers all of it. Bounds and owners are readable without the Screen Recording
/// permission.
fn full_app_on(screen: Id) -> bool {
    // kCGWindowListOptionOnScreenOnly | kCGWindowListExcludeDesktopElements
    let list = cf::Cf(unsafe { CGWindowListCopyWindowInfo(1 | 16, 0) });
    if list.is_null() {
        return false;
    }
    let f = objc::msg_rect(screen, sel!("frame"));
    let sf = NSRect::new(f.origin.x, primary_height() - f.max_y(), f.size.w, f.size.h);
    let me = std::process::id() as i32;
    let n = unsafe { cf::CFArrayGetCount(list.0) };
    for i in 0..n {
        let d = unsafe { cf::CFArrayGetValueAtIndex(list.0, i) };
        let layer = cf::dict_get(d, unsafe { kCGWindowLayer }).and_then(cf::number_value_i32).unwrap_or(-1);
        let pid = cf::dict_get(d, unsafe { kCGWindowOwnerPID }).and_then(cf::number_value_i32).unwrap_or(0);
        if layer != 0 || pid == me {
            continue;
        }
        let Some(bd) = cf::dict_get(d, unsafe { kCGWindowBounds }) else { continue };
        let mut b = NSRect::new(0.0, 0.0, 0.0, 0.0);
        if unsafe { CGRectMakeWithDictionaryRepresentation(bd, &mut b) } == 0 {
            continue;
        }
        let on = b.intersect(&sf);
        if on.size.w < 2.0 || on.size.h < 2.0 {
            continue;
        }
        return b.origin.x <= sf.origin.x && b.origin.y <= sf.origin.y && b.max_x() >= sf.max_x() && b.max_y() >= sf.max_y();
    }
    false
}

/// Where [`dock`] put a bar: the desktop's points, y down from the first screen's top, and
/// whether a full-screen app is on its screen.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Docked {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    pub full_app: bool,
}

/// Docks bar `v` on `edge` (0 left, 1 top, 2 right, 3 bottom) of the screen named `screen`
/// (else its own), `thickness` points across: the whole edge, under the menu bar -- the
/// Dock is the one thing a bar may lie over. Stepped aside (ordered out) for a full-screen
/// app when `hide_for_full`. None when it is not a bar, or there is no screen.
pub fn dock(v: ViewId, edge: i32, thickness: i32, hide_for_full: bool, screen: &str) -> Option<Docked> {
    let _pool = objc::Pool::new();
    let b = slot(v, |s| s.bar).flatten()?;
    if !(0..=3).contains(&edge) {
        return None;
    }
    slot(v, |s| {
        if let Some(b) = s.bar.as_mut() {
            b.stale = false;
        }
    });
    let w = window_of(v);
    let all = objc::array_items(msg!(Id; objc::class(c"NSScreen"), "screens"));
    let named = screens();
    let mut on = all.iter().zip(&named).find(|(_, i)| !screen.is_empty() && i.name == screen).map(|(&s, _)| s).unwrap_or(null_mut());
    if on.is_null() {
        on = msg!(Id; w, "screen");
    }
    if on.is_null() {
        on = msg!(Id; objc::class(c"NSScreen"), "mainScreen");
    }
    if on.is_null() {
        return None;
    }
    let f = objc::msg_rect(on, sel!("frame"));
    let top = f.max_y().min(objc::msg_rect(on, sel!("visibleFrame")).max_y());
    let t = f64::from(thickness);
    let r = match edge {
        0 => NSRect::new(f.origin.x, f.origin.y, t, top - f.origin.y),
        1 => NSRect::new(f.origin.x, top - t, f.size.w, t),
        2 => NSRect::new(f.max_x() - t, f.origin.y, t, top - f.origin.y),
        _ => NSRect::new(f.origin.x, f.origin.y, f.size.w, t),
    };
    slot(v, |s| {
        if let Some(b) = s.bar.as_mut() {
            b.rect = r;
        }
    });
    msg!((); w, "setFrame:display:", r => NSRect, YES => Bool);
    let mut cb = BEHAVIOR_ALL_SPACES | BEHAVIOR_STATIONARY | BEHAVIOR_IGNORES_CYCLE;
    if !hide_for_full {
        cb |= BEHAVIOR_FULL_SCREEN_AUXILIARY;
    }
    msg!((); w, "setCollectionBehavior:", cb => usize);
    let full_app = full_app_on(on);
    let aside = hide_for_full && full_app;
    if aside != b.aside {
        slot(v, |s| {
            if let Some(b) = s.bar.as_mut() {
                b.aside = aside;
            }
        });
        if aside {
            msg!((); w, "orderOut:", null_mut() => Id);
        } else if b.shown {
            msg!((); w, "orderFront:", null_mut() => Id);
            keep_docked(v);
        }
    }
    Some(Docked { x: r.origin.x.round() as i32, y: (primary_height() - r.max_y()).round() as i32, w: r.size.w.round() as i32, h: r.size.h.round() as i32, full_app })
}

/// Whether bar `v` is to be docked again (its screens, Space or the app in front changed).
pub fn dock_stale(v: ViewId) -> bool {
    slot(v, |s| s.bar.is_some_and(|b| b.stale)).unwrap_or(false)
}

/// Whether every popup up is a bar's (its owner a bar's panel, or a popup of one): a
/// bar's menus are up while the app is not active anyway, so its resigning is no reason to
/// close them (DIL's only_bar_popups, 2026-12-03).
pub fn only_bar_popups() -> bool {
    let c = classes();
    with(|s| s.slots.iter().flatten().filter(|x| x.kind == Kind::Popup).all(|x| !x.owner.is_null() && (objc::class_of(x.owner) == c.bar || objc::class_of(x.owner) == c.panel)))
}

/// Whether `v` is a bar's window.
pub fn is_bar(v: ViewId) -> bool {
    slot(v, |s| s.bar.is_some()).unwrap_or(false)
}

/// A screen's visible frame without the strips its docked bars lie on: the work area a Mac
/// has no notion of -- the room a menu opens in, kept off a bar as Windows keeps it off its
/// taskbar.
fn bars_off(screen: Id, mut v: NSRect) -> NSRect {
    let sf = objc::msg_rect(screen, sel!("frame"));
    let bars: Vec<NSRect> = with(|s| s.slots.iter().flatten().filter_map(|x| x.bar).filter(|b| b.shown && !b.aside && b.rect.size.w > 0.0).map(|b| b.rect).collect());
    for b in bars {
        if b.intersect(&sf).size.w <= 0.0 {
            continue;
        }
        let across = b.size.w >= b.size.h; // along the top or the bottom
        let (mid_b, mid_v) = ((b.origin.y + b.max_y()) / 2.0, (v.origin.y + v.max_y()) / 2.0);
        let (mid_bx, mid_vx) = ((b.origin.x + b.max_x()) / 2.0, (v.origin.x + v.max_x()) / 2.0);
        if across && mid_b < mid_v {
            let top = b.max_y();
            if top > v.origin.y {
                v.size.h -= top - v.origin.y;
                v.origin.y = top;
            }
        } else if across {
            v.size.h = v.size.h.min(b.origin.y - v.origin.y);
        } else if mid_bx < mid_vx {
            let right = b.max_x();
            if right > v.origin.x {
                v.size.w -= right - v.origin.x;
                v.origin.x = right;
            }
        } else {
            v.size.w = v.size.w.min(b.origin.x - v.origin.x);
        }
    }
    v
}

extern "C" fn bars_stale(_block: Id, _n: Id) {
    let bars: Vec<ViewId> = with(|s| {
        s.slots
            .iter_mut()
            .enumerate()
            .filter_map(|(i, x)| {
                let b = x.as_mut()?.bar.as_mut()?;
                b.stale = true;
                Some(ViewId(i as u32))
            })
            .collect()
    });
    for v in bars {
        dirty(v);
    }
}

static STALE_DESC: objc::BlockDescriptor = objc::BlockDescriptor::new(c"v@?@");
static STALE_BLOCK: objc::GlobalBlock = objc::GlobalBlock::new(bars_stale as *const c_void, &STALE_DESC);

/// The screens, the Space or the app in front changed: every bar is docked again at its
/// next frame.
fn install_bar_watch() {
    static DONE: std::sync::Once = std::sync::Once::new();
    DONE.call_once(|| {
        let ws: Id = msg!(Id; objc::class(c"NSWorkspace"), "sharedWorkspace");
        let wc: Id = msg!(Id; ws, "notificationCenter");
        for n in ["NSWorkspaceActiveSpaceDidChangeNotification", "NSWorkspaceDidActivateApplicationNotification", "NSWorkspaceDidTerminateApplicationNotification"] {
            let _: Id = msg!(Id; wc, "addObserverForName:object:queue:usingBlock:", objc::ns_string(n) => Id, null_mut() => Id, null_mut() => Id, STALE_BLOCK.as_id() => Id);
        }
        let nc: Id = msg!(Id; objc::class(c"NSNotificationCenter"), "defaultCenter");
        let _: Id = msg!(Id; nc, "addObserverForName:object:queue:usingBlock:", objc::ns_string("NSApplicationDidChangeScreenParametersNotification") => Id, null_mut() => Id, null_mut() => Id, STALE_BLOCK.as_id() => Id);
    });
}

/// Off the screen, the app still running.
pub fn order_out(v: ViewId) {
    let w = window_of(v);
    if !w.is_null() {
        msg!((); w, "orderOut:", null_mut() => Id);
    }
}

pub fn is_visible(v: ViewId) -> bool {
    let w = window_of(v);
    !w.is_null() && objc::is(msg!(Bool; w, "isVisible"))
}

/// Its content, points, keeping the top-left corner.
pub fn resize(v: ViewId, lw: i32, lh: i32) {
    let w = window_of(v);
    if w.is_null() {
        return;
    }
    let mut f = objc::msg_rect_rect(w, sel!("contentRectForFrameRect:"), objc::msg_rect(w, sel!("frame")));
    let top = f.origin.y + f.size.h;
    f.size = NSSize { w: f64::from(lw), h: f64::from(lh) };
    f.origin.y = top - f64::from(lh);
    set_frame(w, objc::msg_rect_rect(w, sel!("frameRectForContentRect:"), f));
}

/// Its content's top-left to (x, y), points from the main screen's top-left.
pub fn move_to(v: ViewId, x: i32, y: i32) {
    let w = window_of(v);
    if w.is_null() {
        return;
    }
    let mut f = objc::msg_rect_rect(w, sel!("contentRectForFrameRect:"), objc::msg_rect(w, sel!("frame")));
    f.origin = NSPoint { x: f64::from(x), y: primary_height() - f64::from(y) - f.size.h };
    set_frame(w, objc::msg_rect_rect(w, sel!("frameRectForContentRect:"), f));
}

/// How small and large the content may be, points, 0 for no limit; a window outside them
/// (not full screen, not zoomed) is put inside them keeping its top-left corner.
pub fn set_size_limits(v: ViewId, min: (i32, i32), max: (i32, i32)) {
    let w = window_of(v);
    if w.is_null() {
        return;
    }
    let (lo_w, lo_h) = (f64::from(min.0.max(1)), f64::from(min.1.max(1)));
    let hi_w = if max.0 > 0 { f64::from(max.0.max(min.0)) } else { f64::MAX };
    let hi_h = if max.1 > 0 { f64::from(max.1.max(min.1)) } else { f64::MAX };
    msg!((); w, "setContentMinSize:", NSSize { w: lo_w, h: lo_h } => NSSize);
    msg!((); w, "setContentMaxSize:", NSSize { w: hi_w, h: hi_h } => NSSize);
    if is_fullscreen(v) || objc::is(msg!(Bool; w, "isZoomed")) {
        return;
    }
    let mut cr = objc::msg_rect_rect(w, sel!("contentRectForFrameRect:"), objc::msg_rect(w, sel!("frame")));
    let nw = cr.size.w.max(lo_w).min(hi_w);
    let nh = cr.size.h.max(lo_h).min(hi_h);
    if nw == cr.size.w && nh == cr.size.h {
        return;
    }
    cr.origin.y += cr.size.h - nh;
    cr.size = NSSize { w: nw, h: nh };
    set_frame(w, objc::msg_rect_rect(w, sel!("frameRectForContentRect:"), cr));
}

/// The content's frame in points, top-left from the main screen's; None while full screen.
pub fn content_frame(v: ViewId) -> Option<(i32, i32, i32, i32)> {
    let w = window_of(v);
    if w.is_null() || is_fullscreen(v) {
        return None;
    }
    let f = objc::msg_rect_rect(w, sel!("contentRectForFrameRect:"), objc::msg_rect(w, sel!("frame")));
    Some((f.origin.x.round() as i32, (primary_height() - f.origin.y - f.size.h).round() as i32, f.size.w.round() as i32, f.size.h.round() as i32))
}

/// Whether enough of a title bar at (x, y) (points, from the main screen's top-left) is on
/// a screen to grab it again: a saved position is used only then.
pub fn on_a_screen(x: i32, y: i32, w: i32, h: i32) -> bool {
    let _pool = objc::Pool::new();
    let bar = NSRect::new(f64::from(x), primary_height() - f64::from(y), f64::from(w.max(1)), 24.0);
    let screens: Id = msg!(Id; objc::class(c"NSScreen"), "screens");
    objc::array_items(screens).into_iter().any(|s| {
        let i = objc::msg_rect(s, sel!("visibleFrame")).intersect(&bar);
        i.size.w >= 80.0 || (h > 0 && i.size.w >= f64::from(w) * 0.5)
    })
}

/// The title bar light or dark, following the app's own look.
pub fn set_dark_titlebar(v: ViewId, dark: bool) {
    let w = window_of(v);
    if w.is_null() {
        return;
    }
    let _pool = objc::Pool::new();
    let name = objc::ns_string(if dark { "NSAppearanceNameDarkAqua" } else { "NSAppearanceNameAqua" });
    let ap: Id = msg!(Id; objc::class(c"NSAppearance"), "appearanceNamed:", name => Id);
    msg!((); w, "setAppearance:", ap => Id);
}

/// A popup's shadow worked out again from what it shows now (AppKit casts a see-through
/// window's shadow from what it last showed when it was ordered in).
pub fn invalidate_shadow_later(v: ViewId) {
    cf::main_after(50, invalidate_shadow, v.0 as usize);
}

extern "C" fn invalidate_shadow(ctx: *mut c_void) {
    let w = window_of(ViewId(ctx as u32));
    if !w.is_null() {
        msg!((); w, "invalidateShadow");
    }
}

/// The view's NSWindow and NSView, for code that sends its own messages (sheets, Metal).
pub fn native(v: ViewId) -> (*mut c_void, *mut c_void) {
    slot(v, |s| (s.window.id(), s.view.id())).unwrap_or((null_mut(), null_mut()))
}

/// A Metal view's CAMetalLayer and its device (null when there is no Metal device).
pub fn metal_layer(v: ViewId) -> (*mut c_void, *mut c_void) {
    let l = slot(v, |s| s.metal).unwrap_or(null_mut());
    if l.is_null() {
        return (null_mut(), null_mut());
    }
    (l, msg!(Id; l, "device"))
}

// ---- OpenGL ----

#[link(name = "OpenGL", kind = "framework")]
unsafe extern "C" {}

/// An OpenGL 4.1 core context for the view, sharing the main one's objects. Apple's
/// software renderer stands in where there is no GPU (a virtual machine).
fn make_gl(v: ViewId) -> bool {
    let view = view_of(v);
    let popup = slot(v, |s| s.kind == Kind::Popup).unwrap_or(false);
    // NSOpenGLPFAOpenGLProfile 4.1 core, colour 24, alpha 8, double buffer, offline
    // renderers allowed, accelerated
    let mut attrs: [u32; 12] = [99, 0x4100, 8, 24, 11, 8, 5, 96, 73, 0, 0, 0];
    let a: Id = msg!(Id; objc::class(c"NSOpenGLPixelFormat"), "alloc");
    let mut pf: Id = msg!(Id; a, "initWithAttributes:", attrs.as_ptr() => *const u32);
    if pf.is_null() {
        attrs[8] = 0;
        let a: Id = msg!(Id; objc::class(c"NSOpenGLPixelFormat"), "alloc");
        pf = msg!(Id; a, "initWithAttributes:", attrs.as_ptr() => *const u32);
    }
    if pf.is_null() {
        return false;
    }
    let share = with(|s| s.share_gl);
    let a: Id = msg!(Id; objc::class(c"NSOpenGLContext"), "alloc");
    let ctx: Id = msg!(Id; a, "initWithFormat:shareContext:", pf => Id, share => Id);
    objc::release(pf);
    if ctx.is_null() {
        return false;
    }
    // frames are paced by the display link, not by a blocking swap
    let zero: i32 = 0;
    msg!((); ctx, "setValues:forParameter:", &raw const zero => *const i32, 222isize => isize);
    if popup {
        msg!((); ctx, "setValues:forParameter:", &raw const zero => *const i32, 236isize => isize);
    }
    msg!((); view, "setWantsBestResolutionOpenGLSurface:", YES => Bool);
    msg!((); ctx, "setView:", view => Id);
    slot(v, |s| s.gl = Obj(ctx));
    with(|s| {
        if s.share_gl.is_null() {
            s.share_gl = ctx;
        }
    });
    true
}

/// The view's context made current; when its size changed, its surface made to follow
/// (DIL's gl_begin: Apple's software renderer still holds the old surface for what it has
/// queued, so all it has queued is finished first; after a live resize it is made afresh).
pub fn gl_make_current(v: ViewId) -> bool {
    let Some((ctx, resized, view)) = slot(v, |s| (s.gl.id(), std::mem::replace(&mut s.gl_resized, false), s.view.id())) else { return false };
    if ctx.is_null() {
        return false;
    }
    msg!((); ctx, "makeCurrentContext");
    if !resized {
        return true;
    }
    gl_finish();
    if objc::is(msg!(Bool; view, "inLiveResize")) {
        msg!((); ctx, "update");
        return true;
    }
    msg!((); ctx, "clearDrawable");
    msg!((); ctx, "setView:", view => Id);
    msg!((); ctx, "update");
    msg!((); ctx, "makeCurrentContext");
    true
}

/// The view's NSOpenGLContext (null for none): what another copy of rdil in the process
/// shares its objects with ([`set_gl_share`]).
pub fn gl_context(v: ViewId) -> *mut c_void {
    slot(v, |s| s.gl.id()).unwrap_or(null_mut())
}

/// The context every GL context made here shares its objects with, when this copy of rdil
/// has no main window of its own (the preview's world draws its Window elements with the
/// textures it made in its shell's context).
///
/// # Safety
/// `ctx` is a live NSOpenGLContext that outlives every context made here.
pub unsafe fn set_gl_share(ctx: *mut c_void) {
    with(|s| s.share_gl = ctx);
}

/// The frame shown.
pub fn gl_flush(v: ViewId) {
    let ctx = slot(v, |s| s.gl.id()).unwrap_or(null_mut());
    if !ctx.is_null() {
        msg!((); ctx, "flushBuffer");
    }
}

fn gl_lib() -> *mut c_void {
    static LIB: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *LIB.get_or_init(|| unsafe { dlopen(c"/System/Library/Frameworks/OpenGL.framework/OpenGL".as_ptr(), 1 | 4) } as usize) as *mut c_void
}

fn gl_finish() {
    let lib = gl_lib();
    if lib.is_null() {
        return;
    }
    let f = unsafe { dlsym(lib, c"glFinish".as_ptr()) };
    if !f.is_null() {
        let f: unsafe extern "C" fn() = unsafe { core::mem::transmute(f) };
        unsafe { f() };
    }
}

unsafe extern "C" {
    fn dlopen(path: *const core::ffi::c_char, mode: i32) -> *mut c_void;
    fn dlsym(lib: *mut c_void, name: *const core::ffi::c_char) -> *mut c_void;
}

/// GL's functions, from the OpenGL framework, for the context current on this thread.
pub fn load_gl() -> Result<crate::gl::Gl, &'static str> {
    let lib = gl_lib();
    if lib.is_null() {
        return Err("no OpenGL framework");
    }
    // SAFETY: a context of this module's is current (gl_make_current), and the framework's
    // symbols are that context's functions (macOS has one GL library for every context).
    unsafe { crate::gl::Gl::load(&mut |name: &CStr| dlsym(lib, name.as_ptr()).cast_const()) }
}

// ---- the system ----

/// Keeps the display awake while on.
pub fn set_keep_awake(on: bool) {
    let mut a = with(|s| std::mem::take(&mut s.awake));
    a.set(on, "rdil app");
    with(|s| s.awake = a);
}

pub fn activate_app() {
    let app = msg!(Id; objc::class(c"NSApplication"), "sharedApplication");
    msg!((); app, "activateIgnoringOtherApps:", YES => Bool);
}

/// The editor the input method speaks for (None: nothing edits). A change of editor drops
/// what was being composed.
pub fn set_ime(state: Option<ImeState>) {
    let (was, now) = with(|s| {
        let was = s.ime.is_some();
        s.ime = state;
        (was, s.ime.is_some())
    });
    let _pool = objc::Pool::new();
    let key = key_view();
    if key.is_null() {
        return;
    }
    let ic: Id = msg!(Id; key, "inputContext");
    if ic.is_null() {
        return;
    }
    if now && !was {
        msg!((); ic, "activate");
    }
    if was && !now {
        for v in views() {
            slot(v, |s| s.marked.clear());
        }
        msg!((); ic, "discardMarkedText");
    }
    if now || was {
        msg!((); ic, "invalidateCharacterCoordinates");
    }
}

/// The Edit menu's states: what the editor with focus can do.
pub(crate) fn edit_states() -> Option<ImeState> {
    with(|s| s.ime.clone())
}

fn key_view() -> Id {
    let app = msg!(Id; objc::class(c"NSApplication"), "sharedApplication");
    let k: Id = msg!(Id; app, "keyWindow");
    let cv: Id = if k.is_null() { null_mut() } else { msg!(Id; k, "contentView") };
    if !cv.is_null() && objc::class_of(cv) == classes().view {
        return cv;
    }
    view_of(ViewId::MAIN)
}

/// The pointer's shape over the windows (Dil.CursorShape).
pub fn set_cursor(dil_shape: i32) {
    let was = with(|s| std::mem::replace(&mut s.cursor, dil_shape));
    if was == dil_shape {
        return;
    }
    let c = objc::class(c"NSCursor");
    if was == 10 {
        msg!((); c, "unhide"); // Dil.BlankCursor hid it
    }
    let cur: Id = match dil_shape {
        2 => msg!(Id; c, "crosshairCursor"),
        4 => msg!(Id; c, "IBeamCursor"),
        5 | 11 => msg!(Id; c, "resizeUpDownCursor"),
        6 | 12 => msg!(Id; c, "resizeLeftRightCursor"),
        // SizeBDiagCursor, SizeFDiagCursor: the arrows a window's corners show are macOS
        // 15's; before it AppKit has no public cursor for a diagonal, and the arrow stays.
        7 | 8 => {
            let diagonal = sel!("frameResizeCursorFromPosition:inDirections:");
            if objc::is(msg!(Bool; c, "respondsToSelector:", diagonal => Sel)) {
                // NSCursorFrameResizePosition: top 1, left 2, bottom 4, right 8; directions: all 3
                let corner: usize = if dil_shape == 7 { 1 | 8 } else { 1 | 2 };
                msg!(Id; c, "frameResizeCursorFromPosition:inDirections:", corner => usize, 3usize => usize)
            } else {
                msg!(Id; c, "arrowCursor")
            }
        }
        13 => msg!(Id; c, "pointingHandCursor"),
        14 => msg!(Id; c, "operationNotAllowedCursor"),
        17 => msg!(Id; c, "openHandCursor"),
        18 | 9 => msg!(Id; c, "closedHandCursor"),
        19 => msg!(Id; c, "dragCopyCursor"),
        21 => msg!(Id; c, "dragLinkCursor"),
        _ => msg!(Id; c, "arrowCursor"),
    };
    if dil_shape == 10 {
        msg!((); c, "hide");
        return;
    }
    msg!((); cur, "set");
}

/// Dil.openUrlExternally(): NSWorkspace. False when nothing could be opened.
pub fn open_url(url: &str) -> bool {
    if url.is_empty() {
        return false;
    }
    let _pool = objc::Pool::new();
    let s = objc::ns_string(url);
    let mut u: Id = msg!(Id; objc::class(c"NSURL"), "URLWithString:", s => Id);
    if u.is_null() || msg!(Id; u, "scheme").is_null() {
        u = msg!(Id; objc::class(c"NSURL"), "fileURLWithPath:", s => Id);
    }
    if u.is_null() {
        return false;
    }
    let ws: Id = msg!(Id; objc::class(c"NSWorkspace"), "sharedWorkspace");
    objc::is(msg!(Bool; ws, "openURL:", u => Id))
}

/// Shows the file in Finder, selected.
pub fn reveal(path: &str) -> bool {
    let _pool = objc::Pool::new();
    let ws: Id = msg!(Id; objc::class(c"NSWorkspace"), "sharedWorkspace");
    objc::is(msg!(Bool; ws, "selectFile:inFileViewerRootedAtPath:", objc::ns_string(path) => Id, objc::ns_string("") => Id))
}

/// The system's share picker for these files (and text), under the middle of the main
/// window's top, where a toolbar's share button would be (DIL's hook_share); with no
/// window, the first file shown in Finder.
pub fn share(paths: &[String], text: &str) -> bool {
    let _pool = objc::Pool::new();
    let mut items: Vec<Id> = paths.iter().map(|p| msg!(Id; objc::class(c"NSURL"), "fileURLWithPath:", objc::ns_string(p) => Id)).filter(|u| !u.is_null()).collect();
    if !text.is_empty() {
        items.push(objc::ns_string(text));
    }
    if items.is_empty() {
        return false;
    }
    let v = view_of(ViewId::MAIN);
    if v.is_null() {
        return paths.first().is_some_and(|p| reveal(p));
    }
    let a: Id = msg!(Id; objc::class(c"NSSharingServicePicker"), "alloc");
    let picker: Id = msg!(Id; a, "initWithItems:", objc::ns_array(&items) => Id);
    let b = objc::msg_rect(v, sel!("bounds"));
    let flipped = objc::is(msg!(Bool; v, "isFlipped"));
    let at = NSRect::new(b.origin.x + b.size.w / 2.0 - 1.0, if flipped { 0.0 } else { b.max_y() - 1.0 }, 2.0, 1.0);
    // NSRectEdgeMinY
    msg!((); picker, "showRelativeToRect:ofView:preferredEdge:", at => NSRect, v => Id, 1usize => usize);
    objc::autorelease(picker);
    true
}

// ---- screens ----

/// A screen as rdil lists it: points on a desktop whose origin is the first screen's
/// top-left.
#[derive(Clone, Debug, Default)]
pub struct ScreenInfo {
    pub name: String,
    pub frame: (f32, f32, f32, f32),
    pub visible: (f32, f32, f32, f32),
    pub scale: f32,
    pub manufacturer: String,
    pub model: String,
    pub serial: String,
    /// px per mm on the physical screen, 0 when unknown
    pub px_per_mm: f32,
    pub refresh_hz: f32,
}

fn display_number(screen: Id) -> u32 {
    if screen.is_null() {
        return 0;
    }
    let desc: Id = msg!(Id; screen, "deviceDescription");
    let n: Id = msg!(Id; desc, "objectForKey:", objc::ns_string("NSScreenNumber") => Id);
    if n.is_null() { 0 } else { msg!(u32; n, "unsignedIntValue") }
}

fn screen_of_window(w: Id) -> Id {
    if w.is_null() { null_mut() } else { msg!(Id; w, "screen") }
}

/// The screens there are, the one with the menu bar first.
pub fn screens() -> Vec<ScreenInfo> {
    let _pool = objc::Pool::new();
    let top = primary_height();
    let all = objc::array_items(msg!(Id; objc::class(c"NSScreen"), "screens"));
    let names: Vec<String> = all.iter().map(|&s| objc::string_of(msg!(Id; s, "localizedName"))).collect();
    let mut out = Vec::new();
    for (i, &s) in all.iter().enumerate() {
        // a second screen of one model is named " (2)"
        let before = names[..i].iter().filter(|n| **n == names[i]).count();
        let name = if before > 0 { format!("{} ({})", names[i], before + 1) } else { names[i].clone() };
        let f = objc::msg_rect(s, sel!("frame"));
        let v = objc::msg_rect(s, sel!("visibleFrame"));
        let k = msg!(f64; s, "backingScaleFactor");
        let facts = cf::display_facts(display_number(s));
        let flip = |r: NSRect| (r.origin.x as f32, (top - (r.origin.y + r.size.h)) as f32, r.size.w as f32, r.size.h as f32);
        out.push(ScreenInfo {
            name,
            frame: flip(f),
            visible: flip(v),
            scale: k as f32,
            manufacturer: facts.manufacturer,
            model: if facts.model != 0 { facts.model.to_string() } else { String::new() },
            serial: if facts.serial != 0 { facts.serial.to_string() } else { String::new() },
            px_per_mm: if facts.mm_w > 0.0 { (f.size.w * k / facts.mm_w) as f32 } else { 0.0 },
            refresh_hz: facts.refresh_hz as f32,
        });
    }
    out
}

/// Which of [`screens`] a window is on.
pub fn screen_index(v: ViewId) -> usize {
    let s = screen_of_window(window_of(v));
    if s.is_null() {
        return 0;
    }
    let all = objc::array_items(msg!(Id; objc::class(c"NSScreen"), "screens"));
    all.iter().position(|&x| x == s).unwrap_or(0)
}

/// That screen's refresh rate, 0 when unknown.
pub fn refresh_hz(v: ViewId) -> f32 {
    cf::display_facts(display_number(screen_of_window(window_of(v)))).refresh_hz as f32
}

/// Into screen `i`'s visible frame, as far from its corner as it was from this one's.
pub fn move_to_screen(v: ViewId, i: usize) {
    let w = window_of(v);
    let all = objc::array_items(msg!(Id; objc::class(c"NSScreen"), "screens"));
    if w.is_null() || i >= all.len() {
        return;
    }
    let cur = screen_of_window(w);
    let from = objc::msg_rect(if cur.is_null() { all[0] } else { cur }, sel!("visibleFrame"));
    let to = objc::msg_rect(all[i], sel!("visibleFrame"));
    let mut f = objc::msg_rect(w, sel!("frame"));
    f.origin.x = to.origin.x + (f.origin.x - from.origin.x);
    f.origin.y = to.origin.y + (f.origin.y - from.origin.y);
    f.origin.x = f.origin.x.min(to.max_x() - f.size.w).max(to.origin.x);
    f.origin.y = f.origin.y.min(to.max_y() - f.size.h).max(to.origin.y);
    set_frame(w, f);
}

/// The visible frame of the screen a popup at `at` (owner px) is mostly on, in the owner
/// view's px: where a popup must stay.
pub fn work_area(owner: Option<ViewId>, at: Option<(f32, f32, f32, f32)>) -> Option<(f32, f32, f32, f32)> {
    let _pool = objc::Pool::new();
    let o = owner_window(owner);
    if o.is_null() {
        return None;
    }
    let k = msg!(f64; o, "backingScaleFactor").max(0.1);
    let ov: Id = msg!(Id; o, "contentView");
    let mut s = screen_of_window(o);
    if let Some(a) = at {
        let r = NSRect::new(f64::from(a.0) / k, f64::from(a.1) / k, f64::from(a.2.max(1.0)) / k, f64::from(a.3.max(1.0)) / k);
        let r = objc::msg_rect_rect(o, sel!("convertRectToScreen:"), objc::msg_rect_rect_id(ov, sel!("convertRect:toView:"), r, null_mut()));
        let mut best = 0.0;
        for x in objc::array_items(msg!(Id; objc::class(c"NSScreen"), "screens")) {
            let i = r.intersect(&objc::msg_rect(x, sel!("frame")));
            if i.size.w * i.size.h > best {
                best = i.size.w * i.size.h;
                s = x;
            }
        }
    }
    if s.is_null() {
        s = msg!(Id; objc::class(c"NSScreen"), "mainScreen");
    }
    if s.is_null() {
        return None;
    }
    let vf = bars_off(s, objc::msg_rect(s, sel!("visibleFrame")));
    let vf = objc::msg_rect_rect(o, sel!("convertRectFromScreen:"), vf);
    let vf = objc::msg_rect_rect_id(ov, sel!("convertRect:fromView:"), vf, null_mut());
    Some(((vf.origin.x * k) as f32, (vf.origin.y * k) as f32, (vf.size.w * k) as f32, (vf.size.h * k) as f32))
}

pub(crate) fn push_event(e: Event) {
    push(e);
}
