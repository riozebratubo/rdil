//! Synthesized NSEvents, handed to rdil's own view as AppKit would hand them (R12's probe,
//! DIL's dil/test/macos): keys, the mouse, a trackpad's precise scroll, the input method's
//! calls. For tests only: the terminal that runs them has no permission to post events to
//! the window server, so they go to the view directly.

#![allow(clippy::undocumented_unsafe_blocks, unused_unsafe)]

use super::appkit::{self, ViewId};
use super::objc::{self, Bool, Id, NSPoint, NSRange, msg, sel};
use core::ffi::c_void;
use core::ptr::null_mut;

const KEY_DOWN: usize = 10;
const KEY_UP: usize = 11;

fn window_number(v: ViewId) -> isize {
    let (w, _) = appkit::native(v);
    if w.is_null() { 0 } else { msg!(isize; w, "windowNumber") }
}

/// A key pressed and released in `v`: its virtual key code, what it types and what it
/// types with no modifier, NSEventModifierFlags.
pub fn key(v: ViewId, code: u16, chars: &str, bare: &str, flags: u64) {
    let _pool = objc::Pool::new();
    let (_, view) = appkit::native(v);
    if view.is_null() {
        return;
    }
    let n = window_number(v);
    for (ty, s) in [(KEY_DOWN, sel!("keyDown:")), (KEY_UP, sel!("keyUp:"))] {
        let e: Id = msg!(Id; objc::class(c"NSEvent"), "keyEventWithType:location:modifierFlags:timestamp:windowNumber:context:characters:charactersIgnoringModifiers:isARepeat:keyCode:",
            ty => usize, NSPoint::default() => NSPoint, flags as usize => usize, 0.0f64 => f64, n => isize, null_mut() => Id,
            objc::ns_string(chars) => Id, objc::ns_string(bare) => Id, objc::NO => Bool, code => u16);
        let f: unsafe extern "C" fn(Id, objc::Sel, Id) = unsafe { core::mem::transmute(objc::objc_msgSend as unsafe extern "C" fn()) };
        unsafe { f(view, s, e) };
    }
}

/// A mouse button (0 left, 1 right) down then up at (x, y) points from the content's
/// top-left of `v`.
pub fn click(v: ViewId, x: f64, y: f64, button: i32, flags: u64) {
    let _pool = objc::Pool::new();
    let (w, view) = appkit::native(v);
    if view.is_null() {
        return;
    }
    let frame = objc::msg_rect(w, sel!("frame"));
    let cr = objc::msg_rect_rect(w, sel!("contentRectForFrameRect:"), frame);
    let p = NSPoint { x, y: cr.size.h - y };
    let n = window_number(v);
    let (down_t, up_t, down_s, up_s) = if button == 1 { (3usize, 4usize, sel!("rightMouseDown:"), sel!("rightMouseUp:")) } else { (1, 2, sel!("mouseDown:"), sel!("mouseUp:")) };
    for (ty, s) in [(down_t, down_s), (up_t, up_s)] {
        let e: Id = msg!(Id; objc::class(c"NSEvent"), "mouseEventWithType:location:modifierFlags:timestamp:windowNumber:context:eventNumber:clickCount:pressure:",
            ty => usize, p => NSPoint, flags as usize => usize, 0.0f64 => f64, n => isize, null_mut() => Id, 0isize => isize, 1isize => isize, 1.0f32 => f32);
        let f: unsafe extern "C" fn(Id, objc::Sel, Id) = unsafe { core::mem::transmute(objc::objc_msgSend as unsafe extern "C" fn()) };
        unsafe { f(view, s, e) };
    }
}

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGEventCreateScrollWheelEvent(source: *const c_void, units: u32, count: u32, wheel1: i32, ...) -> *mut c_void;
    fn CGEventSetIntegerValueField(e: *mut c_void, field: u32, value: i64);
    fn CGEventSetLocation(e: *mut c_void, at: NSPoint);
}

/// A trackpad's precise scroll of `dy` points over (x, y) points of `v`.
pub fn scroll_precise(v: ViewId, x: f64, y: f64, dy: i32) {
    let _pool = objc::Pool::new();
    let (w, view) = appkit::native(v);
    if view.is_null() {
        return;
    }
    // kCGScrollEventUnitPixel, one wheel; kCGScrollWheelEventIsContinuous = 88
    let ce = unsafe { CGEventCreateScrollWheelEvent(core::ptr::null(), 0, 1, dy) };
    if ce.is_null() {
        return;
    }
    unsafe { CGEventSetIntegerValueField(ce, 88, 1) };
    // An event made from a CGEvent has no window: its locationInWindow is the screen point
    // (bottom-left origin). The point is put where that reads as the window's own place.
    let frame = objc::msg_rect(w, sel!("frame"));
    let cr = objc::msg_rect_rect(w, sel!("contentRectForFrameRect:"), frame);
    let top = appkit::primary_height();
    unsafe { CGEventSetLocation(ce, NSPoint { x, y: top - (cr.size.h - y) }) };
    let e: Id = msg!(Id; objc::class(c"NSEvent"), "eventWithCGEvent:", ce => *mut c_void);
    unsafe { super::cf::CFRelease(ce) };
    msg!((); view, "scrollWheel:", e => Id);
}

/// The input method's preedit, as an input method sets it.
pub fn mark(v: ViewId, text: &str) {
    let _pool = objc::Pool::new();
    let (_, view) = appkit::native(v);
    let n = text.encode_utf16().count();
    msg!((); view, "setMarkedText:selectedRange:replacementRange:", objc::ns_string(text) => Id, NSRange { location: n, length: 0 } => NSRange, NSRange { location: objc::NOT_FOUND, length: 0 } => NSRange);
}

/// ...and its commit.
pub fn commit(v: ViewId, text: &str) {
    let _pool = objc::Pool::new();
    let (_, view) = appkit::native(v);
    msg!((); view, "insertText:replacementRange:", objc::ns_string(text) => Id, NSRange { location: objc::NOT_FOUND, length: 0 } => NSRange);
}

/// Whether the view has marked text, and its selected range (UTF-16), as AppKit would ask.
pub fn ime_ranges(v: ViewId) -> (bool, usize, usize) {
    let (_, view) = appkit::native(v);
    let marked = objc::is(msg!(Bool; view, "hasMarkedText"));
    let r = msg!(NSRange; view, "selectedRange");
    (marked, r.location, r.length)
}
