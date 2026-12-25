//! MouseArea (dil_mousearea.cpp), the one input element that is an Item: it has
//! geometry, it holds children the way an Item does, and a pointer inside it is its own.
//! Everything reported is here -- what is pressed, where, with which buttons, whether
//! the pointer is inside -- along with its signals.
//!
//! In rdil it is an Item with the area's handler attached ([`Tree::create_mouse_area`]);
//! the area's state lives with the handler.
//!
//! `mouse.accepted` has no event object to live on, so it is a property: `accepted` is true
//! again before each press, and setting it false inside `onPressed` lets the press through
//! to whatever is underneath.

use crate::Cx;
use crate::container::Container;
use crate::input::{Args, Dispatch, EventPoint, Fire, Handler, HandlerId, Hook, InputEvent, LEFT_BUTTON, PointerDevice, What, drag_threshold, fire, grab_exclusive};
use crate::item::{ItemId, Kind, Tree};
use crate::values::{Ctx, Vec2, fit};

#[derive(Clone, Debug)]
pub struct MouseArea {
    pub hover_enabled: bool,
    pub accepted_buttons: u8,
    /// no Flickable may take a press from it
    pub prevent_stealing: bool,
    /// DIL's `keepAxis` (Drag.XAxis 1, YAxis 2, XAndYAxis 3; 0 none): a press that goes
    /// past the drag threshold along it stays this area's, even on the move that crosses
    /// it -- what a Slider, a Dial or a Switch's knob needs on a page that scrolls the
    /// same way.
    pub keep_axis: i32,
    /// clicks fall through to the next one
    pub propagate_composed_events: bool,
    pub scroll_gesture_enabled: bool,
    /// ms; half the common 800, which felt slow on a phone
    pub press_and_hold_interval: f32,
    /// ms
    pub double_click_interval: f32,
    // The drag group: the item a press moves, along which axes (1 x, 2 y, 3 both),
    // within which bounds (px in the target's parent) and after how far (px; below 0 the
    // platform's). Active once past the threshold.
    pub drag_target: Option<ItemId>,
    pub drag_axis: i32,
    pub drag_min_x: f32,
    pub drag_max_x: f32,
    pub drag_min_y: f32,
    pub drag_max_y: f32,
    pub drag_threshold_px: f32,
    /// drag.smoothed (default): the target moves from where it is once the drag
    /// starts, rather than jumping by the threshold the finger went first.
    pub drag_smoothed: bool,
    /// DIL's spelling of `mouse.accepted`, read once onPressed returns.
    pub accepted: bool,
    /// cursorShape: Dil.CursorShape's number, -1 for none. Shown over the area whether or
    /// not hoverEnabled.
    pub cursor_shape: i32,
    // x, y (dp inside the item), button
    pub on_pressed: Option<Fire>,
    pub on_released: Option<Fire>,
    pub on_clicked: Option<Fire>,
    pub on_double_clicked: Option<Fire>,
    pub on_press_and_hold: Option<Fire>,
    pub on_position_changed: Option<Fire>,
    pub on_entered: Option<Fire>,
    pub on_exited: Option<Fire>,
    pub on_canceled: Option<Fire>,
    pub on_wheel: Option<Fire>,
    /// after each move of the target, as a DragHandler's
    pub on_target_moved: Option<Fire>,
    drag_active: bool,
    /// watching a press a child took (drag.filterChildren)
    filtering: bool,
    /// the target's x and y at the press
    drag_from_x: f32,
    drag_from_y: f32,
    drag_press_x: f32,
    drag_press_y: f32,
    point: i32,
    button: u8,
    /// the pressed point is inside the rect
    inside: bool,
    contains_mouse: bool,
    /// ...and a mouse, not a finger, is what is in it
    by_mouse: bool,
    /// the press down now, or the last, was a mouse's
    press_mouse: bool,
    /// pressAndHold has already fired
    held: bool,
    /// ...or was offered and let go on (propagateComposedEvents)
    hold_told: bool,
    /// a pointer has been over it at least once
    seen: bool,
    /// where the pointer is, in the px its frame is in (to_local())
    mx: f32,
    my: f32,
    /// how fast it was moving, px/s
    vx: f32,
    vy: f32,
    /// when the last click was, for a double one
    last_click: f64,
    last_click_x: f32,
    last_click_y: f32,
    /// ...and its button: a double click is two of the same 
    last_click_button: u8,
}

impl Default for MouseArea {
    fn default() -> MouseArea {
        MouseArea {
            hover_enabled: false,
            accepted_buttons: LEFT_BUTTON,
            prevent_stealing: false,
            keep_axis: 0,
            propagate_composed_events: false,
            scroll_gesture_enabled: true,
            press_and_hold_interval: 400.0,
            double_click_interval: 400.0,
            drag_target: None,
            drag_axis: 3,
            drag_min_x: -1.0e30,
            drag_max_x: 1.0e30,
            drag_min_y: -1.0e30,
            drag_max_y: 1.0e30,
            drag_threshold_px: -1.0,
            drag_smoothed: true,
            accepted: true,
            cursor_shape: -1,
            on_pressed: None,
            on_released: None,
            on_clicked: None,
            on_double_clicked: None,
            on_press_and_hold: None,
            on_position_changed: None,
            on_entered: None,
            on_exited: None,
            on_canceled: None,
            on_wheel: None,
            on_target_moved: None,
            drag_active: false,
            filtering: false,
            drag_from_x: 0.0,
            drag_from_y: 0.0,
            drag_press_x: 0.0,
            drag_press_y: 0.0,
            point: -1,
            button: LEFT_BUTTON,
            inside: false,
            contains_mouse: false,
            by_mouse: false,
            press_mouse: false,
            held: false,
            hold_told: false,
            seen: false,
            mx: 0.0,
            my: 0.0,
            vx: 0.0,
            vy: 0.0,
            last_click: -1.0e9,
            last_click_x: 0.0,
            last_click_y: 0.0,
            last_click_button: 0,
        }
    }
}

impl MouseArea {
    pub fn drag_active(&self) -> bool {
        self.drag_active
    }
    pub fn pressed(&self) -> bool {
        self.point >= 0
    }
    pub fn contains_mouse(&self) -> bool {
        self.contains_mouse
    }
    /// DIL's own: containsMouse when a mouse (or a hovering stylus) put it there, never
    /// for a finger's press.
    pub fn hovered(&self) -> bool {
        self.contains_mouse && self.by_mouse
    }
    pub fn contains_press(&self) -> bool {
        self.point >= 0 && self.inside
    }
    /// DIL's own: the press that is down (or the last one there was) came from a mouse,
    /// not a finger or a pen. What a Slider reads to move on the press itself, as a
    /// desktop's does, where a finger's press waits to see whether it is the page's scroll
    /// (controls review 2026-12-25c).
    pub fn pressed_by_mouse(&self) -> bool {
        self.press_mouse
    }
    pub fn pressed_buttons(&self) -> i32 {
        if self.point >= 0 { self.button as i32 } else { 0 }
    }
    /// How fast it was moving, in pixels a second, as the point last reported -- what a
    /// drag is thrown with when it lets go. Zero once it has rested.
    pub fn velocity_x(&self) -> f32 {
        self.vx
    }
    pub fn velocity_y(&self) -> f32 {
        self.vy
    }
}

/// Which of an area's handlers a click that falls through is offered to.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Composed {
    Clicked,
    DoubleClicked,
    PressAndHold,
}

impl MouseArea {
    fn composed(&self, which: Composed) -> Option<Fire> {
        match which {
            Composed::Clicked => self.on_clicked,
            Composed::DoubleClicked => self.on_double_clicked,
            Composed::PressAndHold => self.on_press_and_hold,
        }
    }
}

impl Tree {
    /// A MouseArea: an Item, with the area's handler on it.
    pub fn create_mouse_area(&mut self, area: MouseArea) -> ItemId {
        let it = self.create(Kind::Item(Container::default()));
        self.attach_handler(it, Handler::area(area));
        it
    }

    /// The handler of the MouseArea `it` is.
    pub fn area_handler(&self, it: ItemId) -> Option<HandlerId> {
        self.get(it)?.handlers.iter().copied().find(|&h| matches!(self.handler(h).map(|hd| &hd.what), Some(What::Area(_))))
    }

    pub fn mouse_area(&self, it: ItemId) -> Option<&MouseArea> {
        match &self.handler(self.area_handler(it)?)?.what {
            What::Area(a) => Some(a),
            _ => None,
        }
    }

    pub fn mouse_area_mut(&mut self, it: ItemId) -> Option<&mut MouseArea> {
        match &mut self.handler_mut(self.area_handler(it)?)?.what {
            What::Area(a) => Some(a),
            _ => None,
        }
    }

    /// drag.filterChildren: a press a MouseArea inside this one took is watched too, and
    /// becomes this area's drag once it passes the threshold.
    pub fn drag_filter_children(&mut self, it: ItemId) -> &mut bool {
        let h = self.area_handler(it).expect("a MouseArea");
        &mut self.handler_mut(h).expect("a MouseArea").filters
    }

    /// Where the pointer is, in the area's own pixels, and 0,0 until one has been over it
    /// -- they start there rather than somewhere off the screen.
    pub fn mouse_x(&self, it: ItemId) -> f32 {
        self.mouse_area(it).map_or(0.0, |a| if a.seen { a.mx - self.frame(it).x } else { 0.0 })
    }

    pub fn mouse_y(&self, it: ItemId) -> f32 {
        self.mouse_area(it).map_or(0.0, |a| if a.seen { a.my - self.frame(it).y } else { 0.0 })
    }
}

fn area(cx: &mut Cx, h: HandlerId) -> Option<&mut MouseArea> {
    match &mut cx.tree.handler_mut(h)?.what {
        What::Area(a) => Some(a),
        _ => None,
    }
}

fn item_of(cx: &Cx, h: HandlerId) -> Option<ItemId> {
    cx.tree.handler(h).and_then(|hd| hd.parent)
}

/// mouseX / mouseY in dp, as a handler is told them.
fn mouse_dp(cx: &Cx, h: HandlerId, c: &Ctx) -> (f32, f32) {
    match item_of(cx, h) {
        Some(it) => (cx.tree.mouse_x(it) / c.scale, cx.tree.mouse_y(it) / c.scale),
        None => (0.0, 0.0),
    }
}

fn set_contains_mouse(cx: &mut Cx, d: Dispatch<'_>, h: HandlerId, inside: bool, by: Option<PointerDevice>) {
    let Some(a) = area(cx, h) else { return };
    if let Some(by) = by {
        a.by_mouse = inside && by != PointerDevice::Touch;
    }
    if !inside {
        a.by_mouse = false;
    }
    if inside == a.contains_mouse {
        return;
    }
    a.contains_mouse = inside;
    let f = if inside { a.on_entered } else { a.on_exited };
    fire(cx, d, f, Args::None);
}

/// Where the screen point is in the area's own coordinates, as the hover is.
fn local(cx: &Cx, h: HandlerId, p: Vec2) -> Vec2 {
    item_of(cx, h).map_or(p, |it| cx.tree.to_local(it, p))
}

/// A point's speed in the area's own axes -- the screen's, turned and scaled as to_local()
/// turns a place.
fn local_velocity(cx: &Cx, h: HandlerId, p: &EventPoint) -> Vec2 {
    let at = local(cx, h, p.pos);
    let on = local(cx, h, Vec2::new(p.pos.x + p.velocity.x, p.pos.y + p.velocity.y));
    Vec2::new(on.x - at.x, on.y - at.y)
}

pub(crate) fn press(cx: &mut Cx, d: Dispatch<'_>, h: HandlerId, c: &Ctx, pi: usize) {
    let p = cx.tree.input.points[pi];
    let Some(a) = area(cx, h) else { return };
    if a.point >= 0 {
        // Busy with one finger, it is still what lies here for the next: a second finger
        // landing on a button that is held went through it and pressed -- and on lifting,
        // clicked -- whatever lay behind. Controls take the point and ignore it. Not
        // an area that only watches a child's press, and not one that hands clicks on.
        if !a.filtering && !a.propagate_composed_events && p.id != a.point && (p.exclusive.is_none() || p.exclusive == Some(h)) && a.accepted_buttons & p.button != 0 {
            let p = &mut cx.tree.input.points[pi];
            p.covered = true;
            p.accepted = true;
        }
        return;
    }
    if a.accepted_buttons & p.button == 0 {
        return;
    }
    let target = a.drag_target;
    let at_target = target.and_then(|t| cx.tree.get(t)).map(|n| (n.x, n.y));
    let at = local(cx, h, p.pos);
    let Some(a) = area(cx, h) else { return };
    // drag.filterChildren: a press something inside took is watched, and taken over once
    // it is a drag of the target. Nothing else is said of it.
    if p.exclusive.is_some() && p.exclusive != Some(h) {
        let Some((tx, ty)) = at_target else { return };
        a.filtering = true;
        a.drag_active = false;
        (a.drag_from_x, a.drag_from_y) = (tx, ty);
        (a.drag_press_x, a.drag_press_y) = (p.pos.x, p.pos.y);
        a.point = p.id;
        a.button = p.button;
        cx.tree.input.points[pi].grab_passive(h);
        return;
    }
    a.filtering = false;
    a.accepted = true; // what onPressed may say no with
    a.drag_active = false;
    if let Some((tx, ty)) = at_target {
        (a.drag_from_x, a.drag_from_y) = (tx, ty);
        (a.drag_press_x, a.drag_press_y) = (p.pos.x, p.pos.y);
    }
    a.point = p.id;
    a.button = p.button;
    a.press_mouse = p.device == PointerDevice::Mouse;
    a.inside = true;
    a.held = false;
    a.hold_told = false;
    // in the area's own coordinates, as the hover is
    (a.mx, a.my) = (at.x, at.y);
    a.seen = true;
    let on_pressed = a.on_pressed;
    set_contains_mouse(cx, d, h, true, Some(p.device));
    let (x, y) = mouse_dp(cx, h, c);
    fire(cx, d, on_pressed, Args::Mouse { x, y, button: p.button as i32 });
    // `accepted = false` in the handler: the press goes on to whatever is underneath, and
    // this area hears no more of it.
    let Some(a) = area(cx, h) else { return };
    if !a.accepted {
        a.point = -1;
        // A mouse over it is still over it; a finger is not hovering, and with the press
        // handed on, nothing here would hear it lift to say it left.
        let stays = a.hover_enabled && p.device == PointerDevice::Mouse && cx.tree.handler_contains(h, p.pos);
        set_contains_mouse(cx, d, h, stays, Some(p.device));
        return;
    }
    if !a.propagate_composed_events {
        cx.tree.input.points[pi].accepted = true;
    }
    grab_exclusive(cx, d, h, c, pi);
}

/// Every other enabled area under the point
/// that takes the button and has the handler hears it, top down, until one keeps it --
/// which it does unless its handler says `accepted = false`.
fn propagate(cx: &mut Cx, d: Dispatch<'_>, h: HandlerId, c: &Ctx, p: &EventPoint, which: Composed) -> bool {
    let Some(button) = area(cx, h).map(|a| a.button) else { return false };
    let mut top = item_of(cx, h);
    while let Some(up) = top.and_then(|t| cx.tree.get(t)).and_then(|n| n.parent) {
        top = Some(up);
    }
    let Some(top) = top else { return false };
    let mut hits = Vec::new();
    cx.tree.view_swap_all();
    cx.tree.hit_at(top, p.pos, &mut hits);
    cx.tree.view_swap_all();
    let s = if c.scale > 0.0 { c.scale } else { 1.0 };
    for other in hits {
        if other == h {
            continue;
        }
        // an area's handler and no other of its kind
        let Some(hd) = cx.tree.handler(other) else { continue };
        if !hd.mouse_area || !hd.enabled {
            continue;
        }
        let What::Area(m) = &hd.what else { continue };
        let Some(f) = m.composed(which).filter(|_| m.accepted_buttons & button != 0) else { continue };
        let Some(it) = hd.parent else { continue };
        let at = cx.tree.to_local(it, p.pos);
        let frame = cx.tree.frame(it);
        if let Some(m) = area(cx, other) {
            m.accepted = true;
        }
        fire(cx, d, Some(f), Args::Mouse { x: (at.x - frame.x) / s, y: (at.y - frame.y) / s, button: button as i32 });
        let Some(m) = area(cx, other) else { continue };
        let kept = m.accepted;
        m.accepted = true;
        if kept {
            return true;
        }
    }
    false
}

pub(crate) fn hook(cx: &mut Cx, d: Dispatch<'_>, h: HandlerId, c: &Ctx, pi: usize, hook: Hook) {
    let p = cx.tree.input.points[pi];
    match hook {
        Hook::Move => moved(cx, d, h, c, pi, &p),
        Hook::Release => released(cx, d, h, c, &p),
        Hook::Cancel => {
            let Some(a) = area(cx, h) else { return };
            if p.id != a.point {
                return;
            }
            a.point = -1;
            a.held = false;
            a.drag_active = false;
            if a.filtering {
                a.filtering = false; // only watching: nothing of ours to cancel
                return;
            }
            let (f, hover) = (a.on_canceled, a.hover_enabled);
            fire(cx, d, f, Args::None);
            if !hover || p.device == PointerDevice::Touch {
                set_contains_mouse(cx, d, h, false, None);
            }
        }
        Hook::Hold => held(cx, d, h, c, &p),
    }
}

fn moved(cx: &mut Cx, d: Dispatch<'_>, h: HandlerId, c: &Ctx, pi: usize, p: &EventPoint) {
    let at = local(cx, h, p.pos);
    // in the area's own axes, as mouseX and mouseY are
    let v = local_velocity(cx, h, p);
    let Some(a) = area(cx, h) else { return };
    if p.id != a.point {
        return;
    }
    (a.mx, a.my) = (at.x, at.y);
    (a.vx, a.vy) = (v.x, v.y);
    a.seen = true;
    // drag.target: past the threshold the target follows the finger.
    if let Some(target) = a.drag_target {
        let (dx, dy) = (p.pos.x - a.drag_press_x, p.pos.y - a.drag_press_y);
        let t = if a.drag_threshold_px >= 0.0 { a.drag_threshold_px } else { drag_threshold(c) };
        if !a.drag_active && ((a.drag_axis & 1 != 0 && dx.abs() > t) || (a.drag_axis & 2 != 0 && dy.abs() > t)) {
            // Watching a child's press: the drag is this area's now, if the child lets it
            // go.
            if a.filtering {
                if !grab_exclusive(cx, d, h, c, pi) {
                    return;
                }
                let Some(a) = area(cx, h) else { return };
                a.filtering = false;
                a.inside = true;
                a.seen = true;
            }
            let Some(a) = area(cx, h) else { return };
            a.drag_active = true;
            // Smoothed, it starts from here: no jump by the threshold.
            if a.drag_smoothed {
                (a.drag_press_x, a.drag_press_y) = (p.pos.x, p.pos.y);
            }
        }
        let Some(a) = area(cx, h) else { return };
        if a.filtering {
            return;
        }
        if a.drag_active {
            let a = a.clone();
            let (mut mx, mut my) = (p.pos.x - a.drag_press_x, p.pos.y - a.drag_press_y);
            // What the finger went in the target's parent's coordinates, which its x and y
            // are in: see DragHandler's move.
            if let Some(holder) = cx.tree.get(target).and_then(|n| n.parent) {
                let (from, to) = (cx.tree.to_local(holder, Vec2::new(a.drag_press_x, a.drag_press_y)), cx.tree.to_local(holder, p.pos));
                (mx, my) = (to.x - from.x, to.y - from.y);
            }
            if let Some(n) = cx.tree.get_mut(target) {
                if a.drag_axis & 1 != 0 {
                    n.x = fit(a.drag_from_x + mx, a.drag_min_x, a.drag_max_x);
                }
                if a.drag_axis & 2 != 0 {
                    n.y = fit(a.drag_from_y + my, a.drag_min_y, a.drag_max_y);
                }
            }
            cx.tree.relayout(target);
            cx.tree.request_layout();
            fire(cx, d, a.on_target_moved, Args::None);
        }
    } else if a.filtering {
        return;
    }
    let inside = cx.tree.handler_contains(h, p.pos);
    let Some(a) = area(cx, h) else { return };
    if inside != a.inside {
        a.inside = inside;
        set_contains_mouse(cx, d, h, inside, Some(p.device));
    }
    let Some(a) = area(cx, h) else { return };
    let (f, button) = (a.on_position_changed, a.button);
    let (x, y) = mouse_dp(cx, h, c);
    fire(cx, d, f, Args::Mouse { x, y, button: button as i32 });
}

fn held(cx: &mut Cx, d: Dispatch<'_>, h: HandlerId, c: &Ctx, p: &EventPoint) {
    let Some(a) = area(cx, h) else { return };
    // Only with an onPressAndHold to say it to, as MouseArea starts its hold timer
    // only when pressAndHold is connected: with none, a long press is still a click when
    // it lets go. ...or, with propagateComposedEvents, an area beneath that has one.
    if p.id != a.point || a.held || a.hold_told || a.press_and_hold_interval <= 0.0 || (a.on_press_and_hold.is_none() && !a.propagate_composed_events) {
        return;
    }
    // not while it drags its target
    if a.drag_active {
        return;
    }
    let interval = a.press_and_hold_interval as f64;
    if (c.time - p.press_frame) * 1000.0 < interval {
        cx.tree.want_frame_at(p.press_frame + interval / 1000.0);
        return;
    }
    if !cx.tree.handler_contains(h, p.pos) {
        return;
    }
    // A hold nobody kept is not one: the release still clicks.
    let Some(a) = area(cx, h) else { return };
    a.hold_told = true;
    a.accepted = a.on_press_and_hold.is_some();
    let (f, button, falls) = (a.on_press_and_hold, a.button, a.propagate_composed_events);
    let (x, y) = mouse_dp(cx, h, c);
    fire(cx, d, f, Args::Mouse { x, y, button: button as i32 });
    let kept = area(cx, h).is_some_and(|a| a.accepted) || (falls && propagate(cx, d, h, c, p, Composed::PressAndHold));
    if let Some(a) = area(cx, h) {
        a.held = kept;
        a.accepted = true;
    }
}

fn released(cx: &mut Cx, d: Dispatch<'_>, h: HandlerId, c: &Ctx, p: &EventPoint) {
    let at = local(cx, h, p.pos);
    let v = local_velocity(cx, h, p); // how it was moving as it left
    let inside = cx.tree.handler_contains(h, p.pos);
    let Some(a) = area(cx, h) else { return };
    if p.id != a.point {
        return;
    }
    // A child's press watched to the end and never taken: nothing to say.
    if a.filtering {
        a.filtering = false;
        a.point = -1;
        a.drag_active = false;
        return;
    }
    let button = a.button;
    (a.mx, a.my) = (at.x, at.y);
    (a.vx, a.vy) = (v.x, v.y);
    a.seen = true;
    a.point = -1;
    // The order: onReleased while drag.active still reads true, no click if it dragged
    // the target, and only then is the drag over.
    let dragged = a.drag_active;
    // Where it is let go is where it is: a release can carry a place no move said first.
    if inside != a.inside {
        a.inside = inside;
        set_contains_mouse(cx, d, h, inside, Some(p.device));
    }
    let Some(a) = area(cx, h) else { return };
    let f = a.on_released;
    let (x, y) = mouse_dp(cx, h, c);
    fire(cx, d, f, Args::Mouse { x, y, button: button as i32 });
    let Some(a) = area(cx, h) else { return };
    // A press that turned into a press-and-hold is not also a click.
    if inside && !a.held && !dragged {
        let (dx, dy) = (p.pos.x - a.last_click_x, p.pos.y - a.last_click_y);
        let slop = drag_threshold(c) * 2.0;
        // two clicks of ONE button
        let again = button == a.last_click_button && dx * dx + dy * dy <= slop * slop && (c.time - a.last_click) * 1000.0 <= a.double_click_interval as f64;
        // The second click of a double says doubleClicked INSTEAD of clicked
        // MouseArea does with a doubleClicked handler connected; with none, two quick
        // clicks are two ordinary clicks.
        let doubled = again && a.on_double_clicked.is_some();
        a.accepted = true;
        let (on_clicked, on_double, falls) = (a.on_clicked, a.on_double_clicked, a.propagate_composed_events);
        let (x, y) = mouse_dp(cx, h, c);
        let args = Args::Mouse { x, y, button: button as i32 };
        if doubled {
            fire(cx, d, on_double, args);
        } else {
            fire(cx, d, on_clicked, args);
        }
        // propagateComposedEvents: what this area did not keep -- it has no handler for
        // it, or its handler said `accepted = false` -- goes on to the areas under the
        // point.
        if falls {
            let kept = area(cx, h).is_some_and(|a| a.accepted);
            if let Some(a) = area(cx, h) {
                a.button = button;
            }
            if doubled {
                if !kept {
                    propagate(cx, d, h, c, p, Composed::DoubleClicked);
                }
            } else {
                if again {
                    propagate(cx, d, h, c, p, Composed::DoubleClicked);
                }
                if on_clicked.is_none() || !kept {
                    propagate(cx, d, h, c, p, Composed::Clicked);
                }
            }
        }
        let Some(a) = area(cx, h) else { return };
        a.accepted = true;
        // A double click is two clicks, not three: the second one starts over.
        a.last_click = if again { -1.0e9 } else { c.time };
        (a.last_click_x, a.last_click_y) = (p.pos.x, p.pos.y);
        a.last_click_button = button;
    }
    let Some(a) = area(cx, h) else { return };
    a.held = false;
    a.hold_told = false;
    a.drag_active = false;
    // A finger that lifts is nowhere: only a mouse or a stylus stays over the area, and
    // only when the area follows hovering.
    if !a.hover_enabled || p.device == PointerDevice::Touch {
        set_contains_mouse(cx, d, h, false, None);
    }
}

pub(crate) fn hover(cx: &mut Cx, d: Dispatch<'_>, h: HandlerId, p: Vec2, inside: bool) {
    let Some(a) = area(cx, h) else { return };
    // While it holds a press, the press says whether the pointer is inside. A mouse's own
    // press gets no hover pass at all, but a finger's does when a mouse rests somewhere in
    // the window: that pass told the area the MOUSE was not over it.
    if a.point >= 0 && !a.filtering {
        return;
    }
    if !a.hover_enabled {
        if a.point < 0 {
            set_contains_mouse(cx, d, h, false, None);
        }
        return;
    }
    // Where it is, only while it is over the area: mouseX stays where the pointer
    // last was inside rather than following it out of the item.
    if inside {
        (a.mx, a.my) = (p.x, p.y);
        a.seen = true;
    }
    set_contains_mouse(cx, d, h, inside, Some(PointerDevice::Mouse)); // only a mouse or a stylus hovers
}

pub(crate) fn wheel(cx: &mut Cx, d: Dispatch<'_>, h: HandlerId, c: &Ctx, e: &InputEvent) -> bool {
    let Some(a) = area(cx, h) else { return false };
    if !a.scroll_gesture_enabled || a.on_wheel.is_none() {
        return false;
    }
    let f = a.on_wheel;
    // in dp from the area's corner, as onPressed and the rest say where
    let p = cx.tree.handler_local(h, Vec2::new(e.x, e.y));
    let s = if c.scale > 0.0 { c.scale } else { 1.0 };
    fire(cx, d, f, Args::Wheel { dx: e.wheel_x, dy: e.wheel_y, x: p.x / s, y: p.y / s });
    true
}

/// An area dragging its `drag.target` keeps the point, as MouseArea keeps the mouse
/// from the move its drag starts on: a Flickable around it does not take the gesture over.
/// That includes the very move that takes the point past the threshold along the drag's
/// axis. A move across the drag's axis is still the list's.
pub(crate) fn yields_point(t: &Tree, h: HandlerId, a: &MouseArea, c: &Ctx, p: &EventPoint) -> bool {
    // `preventStealing`: nothing may take the gesture away while this area holds it
    if a.prevent_stealing {
        return false;
    }
    if p.id != a.point {
        return true;
    }
    // keepAxis: a press gone past the threshold the Flickable uses, along that axis, in
    // the area's own coordinates. With one axis, only while the press has gone further
    // along it than across: what went mostly across is a scroll.
    if a.keep_axis != 0 && !a.filtering {
        let it = t.handler(h).and_then(|hd| hd.parent);
        let to = |q: Vec2| it.map_or(q, |it| t.to_local(it, q));
        let (at, down) = (to(p.pos), to(p.press_pos));
        let th = drag_threshold(c);
        let (ax, ay) = ((at.x - down.x).abs(), (at.y - down.y).abs());
        let keep = match a.keep_axis {
            1 => ax > th && ax > ay,
            2 => ay > th && ay > ax,
            _ => ax > th || ay > th,
        };
        if keep {
            return false;
        }
    }
    if a.drag_target.is_none() || a.filtering {
        return true;
    }
    if a.drag_active {
        return false;
    }
    let (dx, dy) = (p.pos.x - a.drag_press_x, p.pos.y - a.drag_press_y);
    let th = if a.drag_threshold_px >= 0.0 { a.drag_threshold_px } else { drag_threshold(c) };
    !((a.drag_axis & 1 != 0 && dx.abs() > th) || (a.drag_axis & 2 != 0 && dy.abs() > th))
}
