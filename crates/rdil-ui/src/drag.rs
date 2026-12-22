//! DragHandler (dil_drag.cpp): one finger moving. It watches the press passively, and
//! takes the point for itself once it has travelled past the drag threshold on an axis it
//! follows -- which is what lets a Flickable or a ScrollView underneath take a drag that
//! starts on a draggable thing, and what makes this one win once it is moving.
//!
//! Bind geometry to the translation:
//!
//! ```text
//!     Rectangle { x: 20 + chipDrag.activeTranslation.x; DragHandler { id: chipDrag } }
//! ```
//!
//! or give it a `target`, which it moves from where it was when the drag started.

use crate::Cx;
use crate::input::{Args, Dispatch, Fire, HandlerId, Hook, What, drag_threshold, fire, grab_exclusive};
use crate::item::ItemId;
use crate::values::{Ctx, Vec2, fit};

#[derive(Clone, Debug)]
pub struct DragHandler {
    /// xAxis.enabled
    pub x_axis: bool,
    /// yAxis.enabled
    pub y_axis: bool,
    /// dragThreshold; < 0 means the usual 8 dp
    pub threshold: f32,
    /// `target`: the item a drag moves, from where it was when the drag started by
    /// the drag's translation, within xAxis/yAxis's minimum and maximum (px in its
    /// parent). After each move it says so through on_target_moved, which rdilc wires to
    /// what replaces the item's x and y bindings, as a handler's write does.
    pub target: Option<ItemId>,
    pub x_min: f32,
    pub x_max: f32,
    pub y_min: f32,
    pub y_max: f32,
    pub on_target_moved: Option<Fire>,
    pub on_active_changed: Option<Fire>,
    pub on_translation_changed: Option<Fire>,
    point: i32,
    /// where the point went down (the window's px)
    px: f32,
    py: f32,
    active: bool,
    /// what earlier drags left
    kept_x: f32,
    kept_y: f32,
    /// this drag
    active_x: f32,
    active_y: f32,
    /// where this drag started counting
    ox: f32,
    oy: f32,
    cx: f32,
    cy: f32,
    /// how the point was moving
    vx: f32,
    vy: f32,
    /// the target's x and y as this drag started
    tx0: f32,
    ty0: f32,
}

impl Default for DragHandler {
    fn default() -> DragHandler {
        DragHandler { x_axis: true, y_axis: true, threshold: -1.0, target: None, x_min: -1.0e30, x_max: 1.0e30, y_min: -1.0e30, y_max: 1.0e30, on_target_moved: None, on_active_changed: None, on_translation_changed: None, point: -1, px: 0.0, py: 0.0, active: false, kept_x: 0.0, kept_y: 0.0, active_x: 0.0, active_y: 0.0, ox: 0.0, oy: 0.0, cx: 0.0, cy: 0.0, vx: 0.0, vy: 0.0, tx0: 0.0, ty0: 0.0 }
    }
}

impl DragHandler {
    // `translation` carries across drags, `activeTranslation` is this one, and
    // both are px.
    pub fn active(&self) -> bool {
        self.point >= 0 && self.active
    }
    pub fn translation_x(&self) -> f32 {
        self.kept_x + self.active_x
    }
    pub fn translation_y(&self) -> f32 {
        self.kept_y + self.active_y
    }
    pub fn active_translation_x(&self) -> f32 {
        self.active_x
    }
    pub fn active_translation_y(&self) -> f32 {
        self.active_y
    }
    /// centroid.scenePosition: the window's px.
    pub fn scene_centroid(&self) -> Vec2 {
        Vec2::new(self.cx, self.cy)
    }
    /// Where the point went down, the window's px.
    pub fn scene_press(&self) -> Vec2 {
        Vec2::new(self.px, self.py)
    }
    /// centroid.velocity: how the point was moving, px a second, held through the
    /// release so the handler that hears `active` go false can still ask how fast the
    /// finger was going as it lifted. A cancelled drag reads 0.
    pub fn velocity_x(&self) -> f32 {
        self.vx
    }
    pub fn velocity_y(&self) -> f32 {
        self.vy
    }
}

impl crate::Tree {
    pub fn drag_handler(&self, h: HandlerId) -> Option<&DragHandler> {
        match &self.handler(h)?.what {
            What::Drag(x) => Some(x),
            _ => None,
        }
    }

    /// centroid.position of a DragHandler: in the parent item's own coordinates
    /// (px), as a MouseArea's x and y are.
    pub fn drag_centroid(&self, h: HandlerId) -> Vec2 {
        self.drag_handler(h).map_or(Vec2::default(), |x| self.handler_local(h, x.scene_centroid()))
    }

    /// centroid.pressPosition: where the point went down, in the parent item's own
    /// coordinates (px).
    pub fn drag_press(&self, h: HandlerId) -> Vec2 {
        self.drag_handler(h).map_or(Vec2::default(), |x| self.handler_local(h, x.scene_press()))
    }
}

fn drag(cx: &mut Cx, h: HandlerId) -> Option<&mut DragHandler> {
    match &mut cx.tree.handler_mut(h)?.what {
        What::Drag(x) => Some(x),
        _ => None,
    }
}

pub(crate) fn press(cx: &mut Cx, h: HandlerId, pi: usize) {
    let p = cx.tree.input.points[pi];
    let Some(x) = drag(cx, h) else { return };
    if x.point >= 0 {
        return; // one finger; two are a pinch
    }
    x.point = p.id;
    x.active = false;
    (x.active_x, x.active_y) = (0.0, 0.0);
    (x.cx, x.cy) = (p.pos.x, p.pos.y);
    (x.px, x.py) = (p.pos.x, p.pos.y);
    (x.vx, x.vy) = (0.0, 0.0);
    // Passively, so a ScrollView underneath still hears the press: whichever of the two
    // passes its threshold first takes the gesture.
    cx.tree.input.points[pi].grab_passive(h);
}

/// What this drag moved joins what earlier ones did, which is what `translation`
/// is; `activeTranslation` goes back to nothing.
fn finish(cx: &mut Cx, d: Dispatch<'_>, h: HandlerId, keep: bool) {
    let Some(x) = drag(cx, h) else { return };
    let was = x.active;
    if keep {
        x.kept_x += x.active_x;
        x.kept_y += x.active_y;
    }
    x.active = false;
    (x.active_x, x.active_y) = (0.0, 0.0);
    x.point = -1;
    let f = x.on_active_changed;
    if was {
        fire(cx, d, f, Args::None);
    }
}

pub(crate) fn hook(cx: &mut Cx, d: Dispatch<'_>, h: HandlerId, c: &Ctx, pi: usize, hook: Hook) {
    let p = cx.tree.input.points[pi];
    let Some(x) = drag(cx, h) else { return };
    if p.id != x.point {
        return;
    }
    match hook {
        Hook::Move => {
            (x.cx, x.cy) = (p.pos.x, p.pos.y);
            (x.vx, x.vy) = (p.velocity.x, p.velocity.y);
            if !x.active {
                // Only movement along an axis this handler follows counts, so a horizontal
                // drag never starts a vertical-only one.
                let t = if x.threshold >= 0.0 { x.threshold } else { drag_threshold(c) };
                let dx = if x.x_axis { p.pos.x - p.press_pos.x } else { 0.0 };
                let dy = if x.y_axis { p.pos.y - p.press_pos.y } else { 0.0 };
                if dx * dx + dy * dy <= t * t {
                    return;
                }
                if !grab_exclusive(cx, d, h, c, pi) {
                    return;
                }
                // From here rather than from the press, so what follows the drag does not
                // jump by the threshold the moment it starts.
                let target = drag(cx, h).and_then(|x| x.target);
                let at = target.and_then(|t| cx.tree.get(t)).map(|n| (n.x, n.y));
                let Some(x) = drag(cx, h) else { return };
                x.active = true;
                (x.ox, x.oy) = (p.pos.x, p.pos.y);
                if let Some((tx, ty)) = at {
                    (x.tx0, x.ty0) = (tx, ty);
                }
                let f = x.on_active_changed;
                fire(cx, d, f, Args::None);
                return;
            }
            if p.exclusive != Some(h) {
                return;
            }
            x.active_x = if x.x_axis { p.pos.x - x.ox } else { 0.0 };
            x.active_y = if x.y_axis { p.pos.y - x.oy } else { 0.0 };
            let x = x.clone();
            // The target follows, from where it was as the drag started -- by what the
            // finger went in the coordinates the target's x and y are in, its parent's:
            // half as far inside a parent drawn twice the size, along the parent's own
            // axes inside one that is turned.
            if let Some(target) = x.target {
                let (mut mx, mut my) = (p.pos.x - x.ox, p.pos.y - x.oy);
                if let Some(holder) = cx.tree.get(target).and_then(|n| n.parent) {
                    let (from, to) = (cx.tree.to_local(holder, Vec2::new(x.ox, x.oy)), cx.tree.to_local(holder, p.pos));
                    (mx, my) = (to.x - from.x, to.y - from.y);
                }
                if let Some(n) = cx.tree.get_mut(target) {
                    if x.x_axis {
                        n.x = fit(x.tx0 + mx, x.x_min, x.x_max);
                    }
                    if x.y_axis {
                        n.y = fit(x.ty0 + my, x.y_min, x.y_max);
                    }
                }
                cx.tree.relayout(target);
                cx.tree.request_layout();
                fire(cx, d, x.on_target_moved, Args::None);
            }
            fire(cx, d, x.on_translation_changed, Args::None);
        }
        Hook::Release => {
            (x.vx, x.vy) = (p.velocity.x, p.velocity.y); // how it was moving as it left
            finish(cx, d, h, true);
        }
        Hook::Cancel => {
            (x.vx, x.vy) = (0.0, 0.0); // a taken-away point was not flicked
            finish(cx, d, h, true);
        }
        Hook::Hold => {}
    }
}
