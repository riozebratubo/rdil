//! WheelHandler and HoverHandler (dil_wheel.cpp), the two a touch screen never produces.
//! One file for both, because a screen that wants one usually wants the other: they are
//! what a desktop or a phone with a mouse attached adds.

use crate::Cx;
use crate::input::{Args, Dispatch, Fire, HandlerId, InputEvent, What, fire};
use crate::values::{Ctx, Vec2};

/// Wheel notches over its element, : `rotation` accumulates degrees,
/// fifteen to a notch, and `onWheel` carries the notches themselves.
#[derive(Clone, Debug)]
pub struct WheelHandler {
    /// orientation: Dil.Vertical
    pub vertical: bool,
    pub invertible: bool,
    /// false lets what is underneath scroll as well
    pub accepts: bool,
    /// acceptedModifiers: the keys that must be held, exactly, for a turn to be this
    /// handler's; anything else passes to what is underneath.
    /// Dil.KeyboardModifierMask, the default, takes a turn whatever is held.
    pub accepted_modifiers: i32,
    /// deltaX, deltaY (notches), x, y (dp, from the corner of the item it is on)
    pub on_wheel: Option<Fire>,
    rotation: f32,
}

/// Dil.KeyboardModifierMask
pub const KEYBOARD_MODIFIER_MASK: i32 = 0xfe00_0000u32 as i32;
/// Dil.KeypadModifier
const KEYPAD_MODIFIER: i32 = 0x2000_0000;

impl Default for WheelHandler {
    fn default() -> WheelHandler {
        WheelHandler { vertical: true, invertible: true, accepts: true, accepted_modifiers: KEYBOARD_MODIFIER_MASK, on_wheel: None, rotation: 0.0 }
    }
}

impl WheelHandler {
    pub fn rotation(&self) -> f32 {
        self.rotation
    }
}

/// A pointer over its element with nothing pressed. Only something that hovers produces
/// this -- a mouse or a stylus -- so on a phone with neither `hovered` is simply always
/// false, and a screen that highlights on hover is correct on both.
#[derive(Clone, Debug, Default)]
pub struct HoverHandler {
    pub on_hovered_changed: Option<Fire>,
    hovered: bool,
    px: f32,
    py: f32,
    /// where the pointer was when `px`, `py` were last worked out, as it came in
    raw: (f32, f32),
}

impl HoverHandler {
    pub fn hovered(&self) -> bool {
        self.hovered
    }
    pub fn point_x(&self) -> f32 {
        self.px
    }
    pub fn point_y(&self) -> f32 {
        self.py
    }
}

impl crate::Tree {
    pub fn wheel_handler(&self, h: HandlerId) -> Option<&WheelHandler> {
        match &self.handler(h)?.what {
            What::Wheel(w) => Some(w),
            _ => None,
        }
    }

    pub fn hover_handler(&self, h: HandlerId) -> Option<&HoverHandler> {
        match &self.handler(h)?.what {
            What::Hover(x) => Some(x),
            _ => None,
        }
    }
}

pub(crate) fn wheel(cx: &mut Cx, d: Dispatch<'_>, h: HandlerId, c: &Ctx, e: &InputEvent) -> bool {
    let Some(What::Wheel(w)) = cx.tree.handler_mut(h).map(|hd| &mut hd.what) else { return false };
    let n = if w.vertical { e.wheel_y } else { e.wheel_x };
    if n == 0.0 {
        return false;
    }
    // Ctrl+wheel to zoom, the plain wheel to scroll: the held keys must be exactly the
    // accepted ones (the keypad bit aside).
    if w.accepted_modifiers != KEYBOARD_MODIFIER_MASK && (e.modifiers & !KEYPAD_MODIFIER) != w.accepted_modifiers {
        return false;
    }
    // A notch counts as fifteen degrees of a wheel, and so does this. `invertible:
    // false` turns back only a wheel the system inverted; rdil's wheel events carry no
    // such flag, so every wheel counts as one that was not inverted.
    w.rotation += n * 15.0;
    let (on_wheel, accepts) = (w.on_wheel, w.accepts);
    // Where the pointer is, in dp from the corner of the item the handler is on, as
    // WheelEvent and every other handler report say.
    if on_wheel.is_some() {
        let p = cx.tree.handler_local(h, Vec2::new(e.x, e.y));
        let s = if c.scale > 0.0 { c.scale } else { 1.0 };
        fire(cx, d, on_wheel, Args::Wheel { dx: e.wheel_x, dy: e.wheel_y, x: p.x / s, y: p.y / s });
    }
    accepts
}

pub(crate) fn hover(cx: &mut Cx, d: Dispatch<'_>, h: HandlerId, p: Vec2, inside: bool) {
    // From the corner of the item the handler is on, as the controls that read `point` take
    // it (a ComboBox's or a Menu's list works out the row under the pointer from it): what
    // came in is only turned back through the item's transforms, so a handler on an item
    // away from the window's corner reported the pointer that much further on, and a list
    // not in a window of its own highlighted the row two below the one under the pointer.
    // Worked out when the pointer moves, not at every pass: an item that moves under a
    // resting pointer -- a list opening there -- is not the pointer moving, and must not
    // take the highlight from the keys.
    let origin = cx.tree.handler(h).and_then(|hd| hd.parent).map(|it| cx.tree.frame(it));
    let Some(What::Hover(x)) = cx.tree.handler_mut(h).map(|hd| &mut hd.what) else { return };
    if (p.x, p.y) != x.raw {
        x.raw = (p.x, p.y);
        (x.px, x.py) = origin.map_or((p.x, p.y), |f| (p.x - f.x, p.y - f.y));
    }
    if inside == x.hovered {
        return;
    }
    x.hovered = inside;
    let f = x.on_hovered_changed;
    fire(cx, d, f, Args::None);
}
