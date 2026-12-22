//! MultiPointTouchArea (dil_touch.h/.cpp): a multi-finger touch area -- an Item, like
//! MouseArea, but grabbing every point inside it up to `maximumTouchPoints` rather than
//! just one.
//!
//! Every signal carries its points (`Args::Touch`):
//!
//!   pressed       the newly-pressed point this event
//!   touchUpdated  every point currently held, after a press, a move or a release
//!   released      the point that just lifted
//!   canceled      the point the platform took away; no touchUpdated follows a cancel

use crate::Cx;
use crate::container::Container;
use crate::input::{Args, Dispatch, EventPoint, Fire, Handler, HandlerId, HandlerKind, Hook, LEFT_BUTTON, PointerDevice, What, fire, grab_exclusive};
use crate::item::{ItemId, Kind, Tree};
use crate::values::Ctx;

/// One finger, with the same fields. Built fresh from a live point every time a signal
/// fires.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TouchPoint {
    pub point_id: i32,
    pub x: f32,
    pub y: f32,
    pub pressed: bool,
    pub start_x: f32,
    pub start_y: f32,
    pub previous_x: f32,
    pub previous_y: f32,
}

const MAX_POINTS: usize = 16;

#[derive(Clone, Debug)]
pub struct MultiPointTouchArea {
    /// A mouse press counts as one more touch point, which is what lets a desktop drive
    /// this at all.
    pub mouse_enabled: bool,
    /// accepted for parity but not enforced
    pub minimum_touch_points: i32,
    pub maximum_touch_points: i32,
    pub on_pressed: Option<Fire>,
    pub on_touch_updated: Option<Fire>,
    pub on_released: Option<Fire>,
    pub on_canceled: Option<Fire>,
    ids: [i32; MAX_POINTS],
    count: usize,
}

impl Default for MultiPointTouchArea {
    fn default() -> MultiPointTouchArea {
        MultiPointTouchArea {
            mouse_enabled: false,
            minimum_touch_points: 0,
            maximum_touch_points: 10,
            on_pressed: None,
            on_touch_updated: None,
            on_released: None,
            on_canceled: None,
            ids: [0; MAX_POINTS],
            count: 0,
        }
    }
}

impl MultiPointTouchArea {
    /// how many points it holds now
    pub fn held(&self) -> usize {
        self.count
    }
    fn slot(&self, id: i32) -> Option<usize> {
        self.ids[..self.count].iter().position(|&x| x == id)
    }
    fn let_go(&mut self, i: usize) {
        self.count -= 1;
        self.ids[i] = self.ids[self.count];
    }
}

impl Tree {
    /// A MultiPointTouchArea: an Item, with the area's handler on it.
    pub fn create_touch_area(&mut self, area: MultiPointTouchArea) -> ItemId {
        let it = self.create(Kind::Item(Container::default()));
        // Only a left press counts as a touch surrogate.
        let mut h = Handler::tap(crate::tap::TapHandler::default());
        crate::input::making::<MultiPointTouchArea>();
        (h.kind, h.item_like, h.buttons, h.what) = (HandlerKind::MouseArea, true, LEFT_BUTTON, What::Touch(area));
        self.attach_handler(it, h);
        it
    }

    pub fn touch_area(&self, it: ItemId) -> Option<&MultiPointTouchArea> {
        self.get(it)?.handlers.iter().find_map(|&h| match &self.handler(h)?.what {
            What::Touch(a) => Some(a),
            _ => None,
        })
    }

    pub fn touch_area_mut(&mut self, it: ItemId) -> Option<&mut MultiPointTouchArea> {
        let h = self.get(it)?.handlers.iter().copied().find(|&h| matches!(self.handler(h).map(|hd| &hd.what), Some(What::Touch(_))))?;
        match &mut self.handler_mut(h)?.what {
            What::Touch(a) => Some(a),
            _ => None,
        }
    }
}

fn area(cx: &mut Cx, h: HandlerId) -> Option<&mut MultiPointTouchArea> {
    match &mut cx.tree.handler_mut(h)?.what {
        What::Touch(a) => Some(a),
        _ => None,
    }
}

/// In the area's own coordinates, as a MouseArea's are: inside something scaled or turned
/// these were the screen's.
fn from(cx: &Cx, h: HandlerId, c: &Ctx, p: &EventPoint, pressed_now: bool) -> TouchPoint {
    let Some(it) = cx.tree.handler(h).and_then(|hd| hd.parent) else { return TouchPoint::default() };
    let f = cx.tree.frame(it);
    let (now, down, was) = (cx.tree.to_local(it, p.pos), cx.tree.to_local(it, p.press_pos), cx.tree.to_local(it, p.last_pos));
    TouchPoint {
        point_id: p.id,
        pressed: pressed_now,
        x: (now.x - f.x) / c.scale,
        y: (now.y - f.y) / c.scale,
        start_x: (down.x - f.x) / c.scale,
        start_y: (down.y - f.y) / c.scale,
        previous_x: (was.x - f.x) / c.scale,
        previous_y: (was.y - f.y) / c.scale,
    }
}

fn snapshot(cx: &mut Cx, h: HandlerId, c: &Ctx) -> Vec<TouchPoint> {
    let Some(a) = area(cx, h) else { return Vec::new() };
    let ids = a.ids[..a.count].to_vec();
    ids.into_iter().filter_map(|id| cx.tree.point_by_id(id).copied()).map(|p| from(cx, h, c, &p, true)).collect()
}

fn updated(cx: &mut Cx, d: Dispatch<'_>, h: HandlerId, c: &Ctx) {
    let f = area(cx, h).and_then(|a| a.on_touch_updated);
    if f.is_some() {
        let pts = snapshot(cx, h, c);
        fire(cx, d, f, Args::Touch(pts));
    }
}

pub(crate) fn press(cx: &mut Cx, d: Dispatch<'_>, h: HandlerId, c: &Ctx, pi: usize) {
    let p = cx.tree.input.points[pi];
    let Some(a) = area(cx, h) else { return };
    if a.count as i32 >= a.maximum_touch_points || a.count >= MAX_POINTS {
        return;
    }
    if p.device != PointerDevice::Touch && !(a.mouse_enabled && p.device == PointerDevice::Mouse) {
        return;
    }
    // Refused (another handler holds the point and keeps it), the point is not this
    // area's: its release and cancel go to the holder.
    if !grab_exclusive(cx, d, h, c, pi) {
        return;
    }
    cx.tree.input.points[pi].accepted = true;
    let Some(a) = area(cx, h) else { return };
    if a.count >= MAX_POINTS {
        return;
    }
    a.ids[a.count] = p.id;
    a.count += 1;
    let f = a.on_pressed;
    let one = from(cx, h, c, &p, true);
    fire(cx, d, f, Args::Touch(vec![one]));
    updated(cx, d, h, c);
}

pub(crate) fn hook(cx: &mut Cx, d: Dispatch<'_>, h: HandlerId, c: &Ctx, pi: usize, hook: Hook) {
    let p = cx.tree.input.points[pi];
    let Some(i) = area(cx, h).and_then(|a| a.slot(p.id)) else { return };
    match hook {
        Hook::Move => updated(cx, d, h, c),
        Hook::Release | Hook::Cancel => {
            let gone = from(cx, h, c, &p, false);
            let Some(a) = area(cx, h) else { return };
            a.let_go(i);
            let f = if hook == Hook::Release { a.on_released } else { a.on_canceled };
            fire(cx, d, f, Args::Touch(vec![gone]));
            // The shape: touchUpdated follows a release too, with the now-smaller
            // set. None follows a cancel.
            if hook == Hook::Release {
                updated(cx, d, h, c);
            }
        }
        Hook::Hold => {}
    }
}
