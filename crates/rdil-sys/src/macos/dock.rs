//! Progress on the Dock tile (DIL's dil_taskbar_progress_macos.mm). The Mac has no progress
//! bar of its own for the Dock, so the tile's content view is replaced while a bar is up:
//! the app's icon, and over its foot a rounded track with the bar in it -- the system's
//! accent colour, yellow while paused, red for an error. Indeterminate is a segment
//! sliding across the track, redrawn by a timer (about 12 a second) that runs only while it
//! shows. [`set`] with [`Mode::None`] puts the plain icon back (contentView nil).
//!
//! One icon for the app: the last change made for any window is what shows.

#![allow(clippy::undocumented_unsafe_blocks)]

use super::objc::{self, BlockDescriptor, GlobalBlock, Id, Imp, NSRect, Sel, msg, ns_string, sel};
use core::ffi::c_void;
use std::sync::Mutex;
use std::time::Instant;

/// What the tile shows (rdil-ui's taskbar::Mode).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    #[default]
    None,
    Indeterminate,
    Normal,
    Paused,
    Error,
}

struct Tile {
    mode: Mode,
    /// 0..100
    value: f64,
    /// 0..1, the indeterminate segment's place
    phase: f64,
    view: usize,
    timer: usize,
    t0: Option<Instant>,
}

static TILE: Mutex<Tile> = Mutex::new(Tile { mode: Mode::None, value: 0.0, phase: 0.0, view: 0, timer: 0, t0: None });

/// one pass of the indeterminate segment
const CYCLE_S: f64 = 1.4;
const TICK_S: f64 = 1.0 / 12.0;

fn rounded(r: NSRect, radius: f64) -> Id {
    msg!(Id; objc::class(c"NSBezierPath"), "bezierPathWithRoundedRect:xRadius:yRadius:", r => NSRect, radius => f64, radius => f64)
}

fn inset(r: NSRect, d: f64) -> NSRect {
    NSRect::new(r.origin.x + d, r.origin.y + d, r.size.w - 2.0 * d, r.size.h - 2.0 * d)
}

extern "C" fn draw_rect(this: Id, _sel: Sel, _dirty: NSRect) {
    let (mode, value, phase) = {
        let t = TILE.lock().unwrap_or_else(|e| e.into_inner());
        (t.mode, t.value, t.phase)
    };
    let b = objc::msg_rect(this, sel!("bounds"));
    let app: Id = msg!(Id; objc::class(c"NSApplication"), "sharedApplication");
    let icon: Id = msg!(Id; app, "applicationIconImage");
    if !icon.is_null() {
        // NSCompositingOperationSourceOver
        msg!((); icon, "drawInRect:fromRect:operation:fraction:", b => NSRect, NSRect::new(0.0, 0.0, 0.0, 0.0) => NSRect, 2usize => usize, 1.0f64 => f64);
    }
    if mode == Mode::None {
        return;
    }
    // the track: across the icon's foot, inset as Finder's copy bar is
    let h = b.size.h * 0.13;
    let ins = b.size.w * 0.10;
    let track = NSRect::new(b.origin.x + ins, b.origin.y + b.size.h * 0.08, b.size.w - 2.0 * ins, h);
    let shade: Id = msg!(Id; objc::class(c"NSColor"), "colorWithCalibratedWhite:alpha:", 0.0f64 => f64, 0.55f64 => f64);
    msg!((); shade, "setFill");
    msg!((); rounded(track, h / 2.0), "fill");

    let colour: Id = match mode {
        Mode::Error => msg!(Id; objc::class(c"NSColor"), "systemRedColor"),
        Mode::Paused => msg!(Id; objc::class(c"NSColor"), "systemYellowColor"),
        _ => msg!(Id; objc::class(c"NSColor"), "controlAccentColor"),
    };
    let inner = inset(track, 1.5);
    let ir = inner.size.h / 2.0;
    let mut bar = inner;
    if mode == Mode::Indeterminate {
        // a third of the track, sliding from just outside its left end to just outside its
        // right one, clipped to the track
        let seg = inner.size.w / 3.0;
        bar.origin.x = inner.origin.x - seg + (inner.size.w + seg) * phase;
        bar.size.w = seg;
    } else {
        bar.size.w = inner.size.w * value.clamp(0.0, 100.0) / 100.0;
        if bar.size.w <= 0.0 {
            return;
        }
    }
    // narrower than its height, a rounded rectangle would bulge past its own ends: the round
    // ends are kept, clipped to the track
    let gc = objc::class(c"NSGraphicsContext");
    msg!((); gc, "saveGraphicsState");
    msg!((); rounded(inner, ir), "addClip");
    msg!((); colour, "setFill");
    msg!((); rounded(bar, ir), "fill");
    msg!((); gc, "restoreGraphicsState");
}

fn view_class() -> objc::Class {
    static C: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *C.get_or_init(|| {
        static MARK: u8 = 0;
        let name = std::ffi::CString::new(format!("RdilDockProgressView_{:x}", core::ptr::from_ref(&MARK) as usize)).unwrap_or_default();
        match objc::ClassBuilder::new(&name, c"NSView") {
            Some(mut b) => {
                let types = std::ffi::CString::new(format!("v@:{}", objc::ENC_RECT)).unwrap_or_default();
                unsafe { b.add(sel!("drawRect:"), core::mem::transmute::<*const (), Imp>(draw_rect as *const ()), &types) };
                b.register() as usize
            }
            None => objc::class(&name) as usize,
        }
    }) as objc::Class
}

fn dock_tile() -> Id {
    let app: Id = msg!(Id; objc::class(c"NSApplication"), "sharedApplication");
    msg!(Id; app, "dockTile")
}

fn redraw(view: Id) {
    msg!((); view, "setNeedsDisplay:", objc::YES => objc::Bool);
    msg!((); dock_tile(), "display");
}

extern "C" fn tick(_block: Id, _timer: Id) {
    let view = {
        let mut t = TILE.lock().unwrap_or_else(|e| e.into_inner());
        if t.view == 0 {
            return;
        }
        let x = t.t0.get_or_insert_with(Instant::now).elapsed().as_secs_f64() / CYCLE_S;
        t.phase = x - x.floor();
        t.view
    };
    redraw(view as Id);
}

static TICK_DESC: BlockDescriptor = BlockDescriptor::new(c"v@?@");
static TICK_BLOCK: GlobalBlock = GlobalBlock::new(tick as *const c_void, &TICK_DESC);

fn stop_timer(t: &mut Tile) {
    if t.timer != 0 {
        msg!((); t.timer as Id, "invalidate");
        objc::release(t.timer as Id);
        t.timer = 0;
    }
}

fn start_timer(t: &mut Tile) {
    if t.timer != 0 {
        return;
    }
    t.t0 = Some(Instant::now());
    let timer: Id = msg!(Id; objc::class(c"NSTimer"), "timerWithTimeInterval:repeats:block:", TICK_S => f64, objc::YES => objc::Bool, TICK_BLOCK.as_id() => Id);
    // common modes: it goes on while a menu is open or a window is dragged
    let rl: Id = msg!(Id; objc::class(c"NSRunLoop"), "mainRunLoop");
    msg!((); rl, "addTimer:forMode:", timer => Id, ns_string("kCFRunLoopCommonModes") => Id);
    t.timer = objc::retain(timer) as usize;
}

/// Shows `mode` (and `value`, 0..100) on the Dock tile. On the main thread.
pub fn set(mode: Mode, value: f64) {
    let _pool = objc::Pool::new();
    let tile = dock_tile();
    if tile.is_null() {
        return;
    }
    let view = {
        let mut t = TILE.lock().unwrap_or_else(|e| e.into_inner());
        t.mode = mode;
        t.value = value;
        if mode == Mode::None {
            stop_timer(&mut t);
            if t.view != 0 {
                objc::release(t.view as Id);
                t.view = 0;
            }
            None
        } else {
            if t.view == 0 {
                let sz: objc::NSSize = {
                    let f: unsafe extern "C" fn(Id, Sel) -> objc::NSSize = unsafe { core::mem::transmute(objc::objc_msgSend as unsafe extern "C" fn()) };
                    unsafe { f(tile, sel!("size")) }
                };
                let a: Id = msg!(Id; view_class(), "alloc");
                t.view = msg!(Id; a, "initWithFrame:", NSRect::new(0.0, 0.0, sz.w, sz.h) => NSRect) as usize;
            }
            if mode == Mode::Indeterminate {
                start_timer(&mut t);
            } else {
                stop_timer(&mut t);
            }
            Some(t.view as Id)
        }
    };
    match view {
        None => {
            msg!((); tile, "setContentView:", core::ptr::null_mut::<c_void>() => Id);
            msg!((); tile, "display");
        }
        Some(v) => {
            let cur: Id = msg!(Id; tile, "contentView");
            if cur != v {
                msg!((); tile, "setContentView:", v => Id);
            }
            redraw(v);
        }
    }
}

/// What the tile shows now, and whether its view is in place (for tests).
pub fn shown() -> (Mode, f64, bool) {
    let t = TILE.lock().unwrap_or_else(|e| e.into_inner());
    let _pool = objc::Pool::new();
    let tile = dock_tile();
    let cur: Id = if tile.is_null() { core::ptr::null_mut() } else { msg!(Id; tile, "contentView") };
    (t.mode, t.value, t.view != 0 && cur as usize == t.view)
}
