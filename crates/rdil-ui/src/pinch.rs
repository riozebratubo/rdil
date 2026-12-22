//! PinchHandler (dil_pinch.cpp): fingers inside it, between minimumPointCount and
//! maximumPointCount of them (two and two unless it says otherwise), so that the
//! scale is how far they are from their centroid on average against where they started,
//! the rotation how far they have turned about it on average, and the translation how far
//! the centroid has gone. A finger landing or lifting mid-gesture keeps what the gesture
//! has come to and goes on from the new set.
//!
//! `target` is scaled and rotated with it about its transformOrigin, and moved so the
//! point under the fingers stays under them.

use crate::Cx;
use crate::input::{Args, Dispatch, Fire, HandlerId, Hook, What, fire, grab_exclusive};
use crate::item::ItemId;
use rdil_render::draw::Mat2D;
use crate::values::{Ctx, Vec2, fit};

const MAX_POINTS: usize = 10;

#[derive(Clone, Debug)]
pub struct PinchHandler {
    pub minimum_scale: f32,
    pub maximum_scale: f32,
    /// degrees
    pub minimum_rotation: f32,
    pub maximum_rotation: f32,
    pub minimum_point_count: i32,
    pub maximum_point_count: i32,
    pub target: Option<ItemId>,
    /// which ways the target is moved
    pub x_axis: bool,
    pub y_axis: bool,
    pub x_min: f32,
    pub x_max: f32,
    pub y_min: f32,
    pub y_max: f32,
    pub on_target_moved: Option<Fire>,
    pub on_active_changed: Option<Fire>,
    pub on_updated: Option<Fire>,
    points: [i32; MAX_POINTS],
    count: usize,
    active: bool,
    // Where the current set of points started: a finger landing or lifting starts these
    // again, with what the gesture had come to kept in base_*.
    start_span: f32,
    /// as of the last update: the next turn is from here
    start_angles: [f32; MAX_POINTS],
    /// the turn since the points last changed, summed
    turn: f32,
    start_cx: f32,
    start_cy: f32,
    base_scale: f32,
    base_rotation: f32,
    base_tx: f32,
    base_ty: f32,
    kept_scale: f32,
    kept_rotation: f32,
    active_scale: f32,
    active_rotation: f32,
    tx: f32,
    ty: f32,
    cx: f32,
    cy: f32,
    // The target as the gesture began: where, how big and turned how far, and the point
    // it turns about.
    t_x0: f32,
    t_y0: f32,
    t_s0: f32,
    t_r0: f32,
    t_pivot0: Vec2,
}

impl Default for PinchHandler {
    fn default() -> PinchHandler {
        PinchHandler {
            minimum_scale: 0.0001,
            maximum_scale: 1.0e6,
            minimum_rotation: -1.0e6,
            maximum_rotation: 1.0e6,
            minimum_point_count: 2,
            maximum_point_count: 2,
            target: None,
            x_axis: true,
            y_axis: true,
            x_min: -1.0e30,
            x_max: 1.0e30,
            y_min: -1.0e30,
            y_max: 1.0e30,
            on_target_moved: None,
            on_active_changed: None,
            on_updated: None,
            points: [-1; MAX_POINTS],
            count: 0,
            active: false,
            start_span: 0.0,
            start_angles: [0.0; MAX_POINTS],
            turn: 0.0,
            start_cx: 0.0,
            start_cy: 0.0,
            base_scale: 1.0,
            base_rotation: 0.0,
            base_tx: 0.0,
            base_ty: 0.0,
            kept_scale: 1.0,
            kept_rotation: 0.0,
            active_scale: 1.0,
            active_rotation: 0.0,
            tx: 0.0,
            ty: 0.0,
            cx: 0.0,
            cy: 0.0,
            t_x0: 0.0,
            t_y0: 0.0,
            t_s0: 1.0,
            t_r0: 0.0,
            t_pivot0: Vec2::default(),
        }
    }
}

impl PinchHandler {
    pub fn active(&self) -> bool {
        self.active
    }
    pub fn scale(&self) -> f32 {
        self.kept_scale * self.active_scale
    }
    pub fn active_scale(&self) -> f32 {
        self.active_scale
    }
    pub fn rotation(&self) -> f32 {
        self.kept_rotation + self.active_rotation
    }
    pub fn active_rotation(&self) -> f32 {
        self.active_rotation
    }
    pub fn translation_x(&self) -> f32 {
        self.tx
    }
    pub fn translation_y(&self) -> f32 {
        self.ty
    }
    pub fn centroid_x(&self) -> f32 {
        self.cx
    }
    pub fn centroid_y(&self) -> f32 {
        self.cy
    }
    pub fn point_count(&self) -> i32 {
        self.count as i32
    }
    fn wants_active(&self) -> bool {
        self.count as i32 >= self.minimum_point_count && self.count as i32 <= self.maximum_point_count
    }
    fn has(&self, id: i32) -> bool {
        self.points[..self.count].contains(&id)
    }
}

impl crate::Tree {
    pub fn pinch_handler(&self, h: HandlerId) -> Option<&PinchHandler> {
        match &self.handler(h)?.what {
            What::Pinch(x) => Some(x),
            _ => None,
        }
    }
}

fn pinch(cx: &mut Cx, h: HandlerId) -> Option<&mut PinchHandler> {
    match &mut cx.tree.handler_mut(h)?.what {
        What::Pinch(x) => Some(x),
        _ => None,
    }
}

fn wrap_degrees(mut d: f32) -> f32 {
    while d > 180.0 {
        d -= 360.0;
    }
    while d < -180.0 {
        d += 360.0;
    }
    d
}

/// What the points say right now.
struct Measure {
    /// how far they are from their centroid on average
    span: f32,
    /// the angle of each about it, degrees
    angles: [f32; MAX_POINTS],
    cx: f32,
    cy: f32,
}

/// None once one of the points has gone.
fn measure(cx: &Cx, x: &PinchHandler) -> Option<Measure> {
    if x.count == 0 {
        return None;
    }
    let mut pts = [Vec2::default(); MAX_POINTS];
    let (mut sx, mut sy) = (0.0f32, 0.0f32);
    for i in 0..x.count {
        pts[i] = cx.tree.point_by_id(x.points[i])?.pos;
        sx += pts[i].x;
        sy += pts[i].y;
    }
    let n = x.count as f32;
    let mut m = Measure { span: 0.0, angles: [0.0; MAX_POINTS], cx: sx / n, cy: sy / n };
    let mut dist = 0.0f32;
    for i in 0..x.count {
        let (dx, dy) = (pts[i].x - m.cx, pts[i].y - m.cy);
        dist += (dx * dx + dy * dy).sqrt();
        m.angles[i] = dy.atan2(dx) * (57.29577951308232_f64 as f32);
    }
    m.span = dist / n;
    Some(m)
}

/// From the points down now: what the gesture has come to is kept, and it goes on from
/// here, so a finger landing or lifting moves nothing by itself.
fn restart(cx: &mut Cx, h: HandlerId) {
    let Some(x) = cx.tree.pinch_handler(h) else { return };
    let m = measure(cx, x);
    let Some(x) = pinch(cx, h) else { return };
    x.base_scale = x.active_scale;
    x.base_rotation = x.active_rotation;
    x.base_tx = x.tx;
    x.base_ty = x.ty;
    x.turn = 0.0;
    if let Some(m) = m {
        (x.start_span, x.start_angles, x.start_cx, x.start_cy) = (m.span, m.angles, m.cx, m.cy);
    }
    (x.cx, x.cy) = (x.start_cx, x.start_cy);
}

fn begin(cx: &mut Cx, d: Dispatch<'_>, h: HandlerId, c: &Ctx) {
    let Some(x) = cx.tree.pinch_handler(h) else { return };
    if !measure(cx, x).is_some_and(|m| m.span > 0.0) {
        return;
    }
    // Every point belongs to the pinch now, so a list underneath stops following whichever
    // of them it was watching. One whose holder will not let it go leaves the pinch
    // inactive.
    let (ids, count) = (x.points, x.count);
    for id in &ids[..count] {
        if let Some(pi) = cx.tree.input.points.iter().position(|p| p.id == *id)
            && !grab_exclusive(cx, d, h, c, pi)
        {
            return;
        }
    }
    let Some(x) = pinch(cx, h) else { return };
    x.active = true;
    x.active_scale = 1.0;
    x.active_rotation = 0.0;
    x.base_scale = 1.0;
    x.base_rotation = 0.0;
    (x.base_tx, x.base_ty, x.tx, x.ty) = (0.0, 0.0, 0.0, 0.0);
    restart(cx, h);
    let target = cx.tree.pinch_handler(h).and_then(|x| x.target);
    if let Some(t) = target {
        let at = cx.tree.get(t).map(|n| (n.x, n.y, n.scale, n.rotation));
        let pivot = cx.tree.origin_point(t);
        if let (Some((tx, ty, ts, tr)), Some(x)) = (at, pinch(cx, h)) {
            (x.t_x0, x.t_y0, x.t_s0, x.t_r0, x.t_pivot0) = (tx, ty, ts, tr, pivot);
            // The limits are on the target's scale and rotation as they are now, not on
            // what earlier gestures added up to.
            x.kept_scale = if ts > 0.0 { ts } else { 1.0 };
            x.kept_rotation = tr;
        }
    }
    let f = cx.tree.pinch_handler(h).and_then(|x| x.on_active_changed);
    fire(cx, d, f, Args::None);
}

fn update(cx: &mut Cx, d: Dispatch<'_>, h: HandlerId) {
    let Some(x) = cx.tree.pinch_handler(h) else { return };
    if !x.active {
        return;
    }
    let Some(m) = measure(cx, x) else { return };
    let Some(x) = pinch(cx, h) else { return };
    // Points that have met say nothing about the scale or the angle: such a frame is
    // passed over, the last spread kept. One kept from a restart() while they met is
    // measured again from here.
    if m.span < 0.5 {
        return;
    }
    if x.start_span < 0.5 {
        x.start_span = m.span;
        x.start_angles = m.angles;
        return;
    }
    // Step by step: this update's change multiplied in, and what that comes to
    // held within the limits.
    x.active_scale = fit(x.active_scale * m.span / x.start_span, x.minimum_scale / x.kept_scale, x.maximum_scale / x.kept_scale);
    x.start_span = m.span;
    // The turn since the last update, added up: each finger's change is the short way
    // round, which a frame's worth of movement always is, and the sum goes past half a
    // turn and on as the fingers do.
    let mut delta = 0.0f32;
    for i in 0..x.count {
        delta += wrap_degrees(m.angles[i] - x.start_angles[i]);
        x.start_angles[i] = m.angles[i];
    }
    let n = x.count as f32;
    // held within the limits the same way, step by step
    x.turn += delta / n;
    x.active_rotation = fit(x.active_rotation + delta / n, x.minimum_rotation - x.kept_rotation, x.maximum_rotation - x.kept_rotation);
    x.tx = x.base_tx + (m.cx - x.start_cx);
    x.ty = x.base_ty + (m.cy - x.start_cy);
    (x.cx, x.cy) = (m.cx, m.cy);
    let x = x.clone();
    if let Some(target) = x.target {
        move_target(cx, d, &x, target);
    }
    fire(cx, d, x.on_updated, Args::None);
}

/// The target scaled and turned about its transformOrigin, and moved so that the point
/// that was under the fingers as the gesture began is under them now.
fn move_target(cx: &mut Cx, d: Dispatch<'_>, x: &PinchHandler, target: ItemId) {
    let s1 = fit(x.t_s0 * x.active_scale, x.minimum_scale, x.maximum_scale);
    let r1 = fit(x.t_r0 + x.active_rotation, x.minimum_rotation, x.maximum_rotation);
    let k = if x.t_s0 != 0.0 { s1 / x.t_s0 } else { 1.0 };
    // v: from the turning point to where the fingers' centroid was, as the translation so
    // far counts it. Turned and scaled with the item, it says where that point of the item
    // has gone; the item moves the difference.
    let v = Vec2::new(x.cx - x.tx - x.t_pivot0.x, x.cy - x.ty - x.t_pivot0.y);
    let rv = Mat2D::rotation(r1 - x.t_r0).map(v);
    let (mut dx, mut dy) = (x.tx + v.x - k * rv.x, x.ty + v.y - k * rv.y);
    // That is on the screen; the target's x and y are in its parent's coordinates.
    if let Some(holder) = cx.tree.get(target).and_then(|n| n.parent) {
        let (zero, by) = (cx.tree.to_local(holder, Vec2::new(0.0, 0.0)), cx.tree.to_local(holder, Vec2::new(dx, dy)));
        (dx, dy) = (by.x - zero.x, by.y - zero.y);
    }
    if let Some(n) = cx.tree.get_mut(target) {
        if x.x_axis {
            n.x = fit(x.t_x0 + dx, x.x_min, x.x_max);
        }
        if x.y_axis {
            n.y = fit(x.t_y0 + dy, x.y_min, x.y_max);
        }
        n.scale = s1;
        n.rotation = r1;
    }
    cx.tree.relayout(target);
    cx.tree.request_layout();
    fire(cx, d, x.on_target_moved, Args::None);
}

fn end(cx: &mut Cx, d: Dispatch<'_>, h: HandlerId) {
    let Some(x) = pinch(cx, h) else { return };
    let was = x.active;
    x.kept_scale *= x.active_scale;
    x.kept_rotation += x.active_rotation;
    x.active_scale = 1.0;
    x.active_rotation = 0.0;
    x.base_scale = 1.0;
    x.base_rotation = 0.0;
    x.active = false;
    let f = x.on_active_changed;
    if was {
        fire(cx, d, f, Args::None);
    }
}

pub(crate) fn press(cx: &mut Cx, d: Dispatch<'_>, h: HandlerId, c: &Ctx, pi: usize) {
    let p = cx.tree.input.points[pi];
    let Some(x) = pinch(cx, h) else { return };
    if x.count >= MAX_POINTS || x.has(p.id) {
        return;
    }
    x.points[x.count] = p.id;
    x.count += 1;
    (x.cx, x.cy) = (p.pos.x, p.pos.y);
    let lacking = (x.count as i32) < x.minimum_point_count;
    cx.tree.input.points[pi].grab_passive(h);
    // Fingers already down inside the item that this one never heard of -- an item above
    // took their press and nothing under it heard it -- are the pinch's too,
    // which hands a handler every point of the touch when a new one lands.
    if lacking {
        for oi in 0..cx.tree.input.points.len() {
            let o = cx.tree.input.points[oi];
            if o.id < 0 {
                continue;
            }
            let Some(x) = cx.tree.pinch_handler(h) else { return };
            if x.count >= MAX_POINTS {
                break;
            }
            if x.has(o.id) || !cx.tree.handler_contains(h, o.pos) {
                continue;
            }
            if let Some(x) = pinch(cx, h) {
                x.points[x.count] = o.id;
                x.count += 1;
            }
            cx.tree.input.points[oi].grab_passive(h);
        }
    }
    let Some(x) = cx.tree.pinch_handler(h) else { return };
    if x.active {
        // One more finger: within the counts it joins the gesture, past them it ends it.
        if x.wants_active() {
            grab_exclusive(cx, d, h, c, pi);
            restart(cx, h);
        } else {
            end(cx, d, h);
        }
    } else if x.wants_active() {
        begin(cx, d, h, c);
    }
}

pub(crate) fn hook(cx: &mut Cx, d: Dispatch<'_>, h: HandlerId, c: &Ctx, pi: usize, hook: Hook) {
    let p = cx.tree.input.points[pi];
    let Some(x) = pinch(cx, h) else { return };
    match hook {
        Hook::Move => {
            if !x.has(p.id) {
                return;
            }
            // Enough fingers down but not its own yet (a holder that would not let one go
            // when the last landed): asked again as they move.
            if !x.active && x.wants_active() {
                begin(cx, d, h, c);
            }
            update(cx, d, h);
        }
        Hook::Release | Hook::Cancel => {
            let Some(at) = x.points[..x.count].iter().position(|&id| id == p.id) else { return };
            for i in at..x.count - 1 {
                x.points[i] = x.points[i + 1];
            }
            x.count -= 1;
            x.points[x.count] = -1;
            // One fewer: the gesture goes on from the points left while there are enough
            // of them, and ends when there are not. Those left keep their place, so a
            // finger landing later starts a new pinch with them.
            if x.active {
                if x.wants_active() {
                    restart(cx, h);
                } else {
                    end(cx, d, h);
                }
            } else if x.wants_active() {
                begin(cx, d, h, c);
            }
        }
        Hook::Hold => {}
    }
}
