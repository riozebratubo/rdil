//! Input: the events a host feeds rdil, and how they reach the handlers (dil_input.cpp, and
//! the hit-testing of dil.cpp).
//!
//! A host pushes raw events as they arrive. A component's build() routes them through its
//! element tree before it recomputes anything, so whatever a handler changes is on screen
//! in that same frame.
//!
//! Routing: A press is offered to the pointer handlers under it, top down. Each
//! may take a passive grab -- it hears the point's moves and its release alongside others
//! -- or an exclusive one, which makes the point its own. A handler that accepts the press
//! keeps it from the items beneath, except for handlers that filter what they hold, as a
//! ScrollView does.
//!
//! **Handlers and what they fire.** A handler is an entry of the tree's handler arena,
//! attached to an item. What a handler tells its screen (a tap, `pressed` changing, a
//! wheel notch) is a [`Fire`]: the component that owns the handler and which of its
//! handlers it is, with what the signal carries as [`Args`]. Routing hands each one to the
//! caller's `dispatch` at the moment it fires -- the component's own generated code, which
//! calls its member directly (DECISIONS D13, D27) -- so a handler that asks its screen
//! something (`mouse.accepted`) reads the answer when the call returns. What fires
//! outside routing (a tick, a layout) waits in the tree's queue for build() to take.
//!
//! The handlers themselves are in tap.rs, wheel.rs (WheelHandler, HoverHandler), drag.rs.

use crate::Cx;
use crate::item::{ItemId, Kind, Tree};
use crate::popup::overlay;
use crate::values::{Ctx, Rect, Vec2};
use rdil_core::Idx;

pub use crate::drag::DragHandler;
pub use crate::mousearea::MouseArea;
pub use crate::pinch::PinchHandler;
pub use crate::tap::{TapHandler, TapPolicy};
pub use crate::wheel::{HoverHandler, WheelHandler};

/// What produced a pointer event. Bits, so a handler can hear several.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum PointerDevice {
    #[default]
    Touch = 1,
    Mouse = 2,
    Stylus = 4,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum InputKind {
    /// a finger lands, or a mouse button goes down
    Press,
    /// a pressed point moves
    #[default]
    Move,
    /// it lifts
    Release,
    /// the platform took the gesture away: every point is gone
    Cancel,
    /// a wheel turned over a point
    Wheel,
    /// a pointer with nothing pressed is at a point
    Hover,
    /// ...and has left the surface
    Leave,
}

/// Mouse buttons, numbered: Dil.LeftButton is 1.
pub const LEFT_BUTTON: u8 = 1;
pub const RIGHT_BUTTON: u8 = 2;
pub const MIDDLE_BUTTON: u8 = 4;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct InputEvent {
    pub kind: InputKind,
    pub device: PointerDevice,
    /// Press and Release: the button that changed
    pub button: u8,
    /// the pointer, the same from press to release
    pub id: i32,
    /// surface px, the space every frame is in
    pub x: f32,
    pub y: f32,
    pub pressure: f32,
    /// Wheel: notches
    pub wheel_x: f32,
    pub wheel_y: f32,
    /// the keys held (modifier bits)
    pub modifiers: i32,
    /// seconds, on the host's clock
    pub time: f64,
}

impl Default for InputEvent {
    fn default() -> InputEvent {
        InputEvent { kind: InputKind::Move, device: PointerDevice::Touch, button: LEFT_BUTTON, id: 0, x: 0.0, y: 0.0, pressure: 1.0, wheel_x: 0.0, wheel_y: 0.0, modifiers: 0, time: 0.0 }
    }
}

/// A handler of the tree.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HandlerId(pub(crate) Idx<Handler>);

/// What a handler tells its screen: the component that owns the handler (its number from
/// [`Tree::new_owner`]), and which of its callbacks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fire {
    pub owner: u32,
    pub index: u32,
}

/// What a fired callback carries.
#[derive(Clone, Debug, PartialEq)]
pub enum Args {
    None,
    /// a key, for a Keys handler: its `accepted` is read when the call returns
    Key(crate::focus::KeyEvent),
    /// a Canvas's requestAnimationFrame: ms since the first frame
    Frame(f64),
    /// a question the screen answers (onBackPressed: whether it took the key)
    Accept(bool),
    /// deltaX, deltaY (notches), x, y (dp, from the corner of the item it is on)
    Wheel { dx: f32, dy: f32, x: f32, y: f32 },
    /// x, y (px inside the item), button
    Mouse { x: f32, y: f32, button: i32 },
    /// where a drag is over a DropArea, dp from its corner
    Drag { x: f32, y: f32 },
    /// the drop action a drag ended with (Drag.onDragFinished)
    Action(i32),
    /// another app's drop: its files, as local paths
    Files(Vec<String>),
    /// another app's drop: its text
    Text(String),
    /// a MultiPointTouchArea's points
    Touch(Vec<crate::touch::TouchPoint>),
    /// an animation's floats: what it writes, or what the component answers a read or a
    /// "where is it going" with (`ok`: it had an answer)
    Values { v: [f32; 4], ok: bool },
    /// what a ListView asks of the component holding its delegate (listview.rs)
    View(Box<crate::listview::ViewCall>),
    /// ...and a TableView (tableview.rs)
    Table(Box<crate::tableview::TableCall>),
    /// ViewTransition.*, for the item a view transition is about to be played for
    ViewTransition(Box<crate::view_transition::ViewTransitionInfo>),
    /// a control's own function the runtime was handed (call.rs, D59): its arguments,
    /// and its answer when the call returns
    Call(Box<crate::call::Call>),
    /// two strings: a Host's onAction (the action's name, the node's id)
    Names(String, String),
}

/// What routing hands each fired callback to: the component whose build() is routing.
pub type Dispatch<'a> = &'a mut dyn FnMut(&mut Cx, Fire, &mut Args);

/// Tells the screen, now.
pub(crate) fn fire(cx: &mut Cx, d: Dispatch<'_>, f: Option<Fire>, mut args: Args) {
    if let Some(f) = f {
        d(cx, f, &mut args);
    }
}

/// Which family a handler belongs to, for permissions that ask about type.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HandlerKind {
    Tap,
    Drag,
    Pinch,
    Wheel,
    Hover,
    MouseArea,
    Flick,
    Drop,
}

// PointerHandler.grabPermissions, with its values.
pub const TAKE_OVER_FORBIDDEN: u16 = 0x00;
pub const CAN_TAKE_OVER_FROM_HANDLERS_OF_SAME_TYPE: u16 = 0x01;
pub const CAN_TAKE_OVER_FROM_HANDLERS_OF_DIFFERENT_TYPE: u16 = 0x02;
pub const CAN_TAKE_OVER_FROM_ITEMS: u16 = 0x04;
pub const CAN_TAKE_OVER_FROM_ANYTHING: u16 = 0x0F;
pub const APPROVES_TAKE_OVER_BY_HANDLERS_OF_SAME_TYPE: u16 = 0x10;
pub const APPROVES_TAKE_OVER_BY_HANDLERS_OF_DIFFERENT_TYPE: u16 = 0x20;
pub const APPROVES_TAKE_OVER_BY_ITEMS: u16 = 0x40;
pub const APPROVES_CANCELLATION: u16 = 0x80;
pub const APPROVES_TAKE_OVER_BY_ANYTHING: u16 = 0xF0;

/// The base of everything that reacts to a pointer: the pointer handlers, the tap behind
/// `onClicked`, and what a ScrollView drags with. A handler is attached to an item, and
/// that item's rectangle, grown by `margin`, is where it hears presses.
#[derive(Clone, Debug)]
pub struct Handler {
    pub parent: Option<ItemId>,
    pub kind: HandlerKind,
    pub enabled: bool,
    /// Hears every press inside its item, even one an item above it accepted, so it can
    /// take the gesture over once it is a drag: what a ScrollView is.
    pub filters: bool,
    /// Grabs as items do (MouseArea, Flickable) rather than as a handler.
    pub item_like: bool,
    /// A MouseArea's own handler, and nothing else's.
    pub mouse_area: bool,
    /// Hears where a hovering pointer is, every frame it moves. Set before the handler is
    /// attached: attaching is what puts it on the list.
    pub wants_hover: bool,
    /// cursorShape (Dil.CursorShape's numbers), -1 for none: the pointer takes the
    /// shape of the topmost handler under it that names one.
    pub cursor_shape: i32,
    // The hover pass's own: where this handler stood among those hovered the last time
    // (-1: it was not), a scratch mark while a pass sorts them, and what it was last told.
    pub(crate) hover_rank: i32,
    pub(crate) hover_mark: bool,
    pub(crate) hover_told: bool,
    /// px beyond the item's rect that still counts
    pub margin: f32,
    /// the PointerDevice bits it hears
    pub devices: u8,
    pub buttons: u8,
    pub grab_permissions: u16,
    pub what: What,
}

/// What kind of handler it is, with that kind's own state.
#[derive(Clone, Debug)]
pub enum What {
    Tap(TapHandler),
    Hover(HoverHandler),
    Wheel(WheelHandler),
    Drag(DragHandler),
    /// a MouseArea's own handler
    Area(MouseArea),
    Pinch(PinchHandler),
    /// a Flickable's finger
    Flick(crate::flick::FlickHandler),
    /// a ScrollBar's handle, taken hold of
    BarGrab(crate::scrollbar::BarGrab),
    /// a MultiPointTouchArea's fingers
    Touch(crate::touch::MultiPointTouchArea),
    /// a text editor's field, handles or bar (their state is the editor's)
    Edit(crate::textinput::EditPart),
    /// a Text's links
    Link(crate::textlink::TextLinkTap),
    /// a TableView's tap, or a header's edge (tableview.rs)
    Table(crate::tableview::TableHand),
    /// a PathView's finger (pathview.rs)
    Path(crate::pathview::PathGrip),
}

// Each kind of handler a flag of its own (D71): set where one is made, asked before the
// dispatch below calls into the kind, so an app without, say, a TableView or a
// PinchHandler carries none of their pointer code. (Hover and Wheel are a few bytes.)
rdil_core::optional!(
    TapHandler,
    DragHandler,
    PinchHandler,
    MouseArea,
    crate::flick::FlickHandler,
    crate::scrollbar::BarGrab,
    crate::touch::MultiPointTouchArea,
    crate::textinput::EditPart,
    crate::textlink::TextLinkTap,
    crate::tableview::TableHand,
    crate::pathview::PathGrip,
);

/// Whether a handler of kind `T` was ever made.
#[inline(always)]
fn made<T: rdil_core::used::Optional>() -> bool {
    T::used().on()
}

/// A handler of kind `T` is being made: only its constructors call this.
#[inline(always)]
pub(crate) fn making<T: rdil_core::used::Optional>() {
    T::used().set();
}

impl Handler {
    fn base(kind: HandlerKind, what: What) -> Handler {
        Handler { parent: None, kind, enabled: true, filters: false, item_like: false, mouse_area: false, wants_hover: false, cursor_shape: -1, hover_rank: -1, hover_mark: false, hover_told: false, margin: 0.0, devices: 0xFF, buttons: LEFT_BUTTON, grab_permissions: CAN_TAKE_OVER_FROM_ITEMS | CAN_TAKE_OVER_FROM_HANDLERS_OF_DIFFERENT_TYPE | APPROVES_TAKE_OVER_BY_ANYTHING, what }
    }

    pub fn tap(tap: TapHandler) -> Handler {
        making::<TapHandler>();
        Handler::base(HandlerKind::Tap, What::Tap(tap))
    }

    /// The TapHandler `onClicked` writes: it takes the press, so nothing beneath is tapped
    /// by the same finger.
    pub fn clicked(on_tapped: Fire) -> Handler {
        let mut t = TapHandler::default();
        (t.on_tapped, t.accept_press) = (Some(on_tapped), true);
        Handler::tap(t)
    }

    /// A pointer over its element with nothing pressed: a mouse or a stylus.
    pub fn hover(hover: HoverHandler) -> Handler {
        Handler { wants_hover: true, devices: PointerDevice::Mouse as u8 | PointerDevice::Stylus as u8, ..Handler::base(HandlerKind::Hover, What::Hover(hover)) }
    }

    pub fn wheel(wheel: WheelHandler) -> Handler {
        Handler { devices: PointerDevice::Mouse as u8, ..Handler::base(HandlerKind::Wheel, What::Wheel(wheel)) }
    }

    pub fn drag(drag: DragHandler) -> Handler {
        making::<DragHandler>();
        Handler::base(HandlerKind::Drag, What::Drag(drag))
    }

    pub fn pinch(pinch: PinchHandler) -> Handler {
        making::<PinchHandler>();
        Handler::base(HandlerKind::Pinch, What::Pinch(pinch))
    }

    /// A MouseArea's own handler: it grabs the way items do, and it hears every
    /// button -- which ones it acts on is `acceptedButtons`, checked when a press arrives.
    pub fn area(area: MouseArea) -> Handler {
        making::<MouseArea>();
        Handler { item_like: true, mouse_area: true, wants_hover: true, buttons: 0xFF, ..Handler::base(HandlerKind::MouseArea, What::Area(area)) }
    }

    pub(crate) fn link(link: crate::textlink::TextLinkTap) -> Handler {
        making::<crate::textlink::TextLinkTap>();
        Handler::base(HandlerKind::Tap, What::Link(link))
    }

    /// One of a text editor's handlers.
    pub(crate) fn editor(kind: HandlerKind, part: crate::textinput::EditPart) -> Handler {
        making::<crate::textinput::EditPart>();
        Handler::base(kind, What::Edit(part))
    }

    /// The shape the pointer takes over it, -1 for none.
    pub fn cursor(&self) -> i32 {
        match &self.what {
            What::Area(a) => a.cursor_shape,
            _ => self.cursor_shape,
        }
    }

    /// Whether `by` may take this handler's exclusive grab away.
    fn approves_takeover(&self, by: &Handler) -> bool {
        if by.item_like {
            return self.grab_permissions & APPROVES_TAKE_OVER_BY_ITEMS != 0;
        }
        self.grab_permissions & (if by.kind == self.kind { APPROVES_TAKE_OVER_BY_HANDLERS_OF_SAME_TYPE } else { APPROVES_TAKE_OVER_BY_HANDLERS_OF_DIFFERENT_TYPE }) != 0
    }

    fn may_take_from(&self, current: &Handler) -> bool {
        // an item asks only whether the one holding the point lets go of it
        if self.item_like {
            return true;
        }
        if current.item_like {
            return self.grab_permissions & CAN_TAKE_OVER_FROM_ITEMS != 0;
        }
        self.grab_permissions & (if current.kind == self.kind { CAN_TAKE_OVER_FROM_HANDLERS_OF_SAME_TYPE } else { CAN_TAKE_OVER_FROM_HANDLERS_OF_DIFFERENT_TYPE }) != 0
    }

    /// Whether hovering it keeps the hover from what it covers: a MouseArea that follows
    /// hovering does; a HoverHandler does not.
    fn blocks_hover(&self) -> bool {
        matches!(&self.what, What::Area(a) if a.hover_enabled)
    }

    fn hears(&self, e: &InputEvent) -> bool {
        if !self.enabled || self.devices & e.device as u8 == 0 {
            return false;
        }
        e.device != PointerDevice::Mouse || self.buttons & e.button != 0
    }
}

pub(crate) const MAX_PASSIVE: usize = 8;
const SAMPLES: usize = 16;
const MAX_POINTS: usize = 10;

/// One point from its press to its release, as the handlers that grab it see it.
#[derive(Clone, Copy, Debug)]
pub struct EventPoint {
    /// -1: this slot tracks nothing
    pub id: i32,
    pub device: PointerDevice,
    pub button: u8,
    /// where it is now
    pub pos: Vec2,
    /// where it was before the latest event
    pub last_pos: Vec2,
    /// where it went down
    pub press_pos: Vec2,
    pub pressure: f32,
    /// host clock, of the latest event
    pub time: f64,
    pub press_time: f64,
    /// Ctx::time of the frame the press was routed in
    pub press_frame: f64,
    /// Pixels per second, fitted through the last tenth of a second of movement the way
    /// Android's VelocityTracker fits it: what a flick is thrown with when the point
    /// lifts. Zero once it has rested.
    pub velocity: Vec2,
    /// Set by a handler that took the press, so items beneath it do not hear it.
    pub accepted: bool,
    pub covered: bool,
    /// The root it went down in: only that root's routing tells its handlers it is being
    /// held.
    pub root: Option<ItemId>,
    pub exclusive: Option<HandlerId>,
    passive: [Option<HandlerId>; MAX_PASSIVE],
    passive_count: usize,
    samples: [(f32, f32, f64); SAMPLES],
    sample_count: usize,
    sample_next: usize,
}

impl Default for EventPoint {
    fn default() -> EventPoint {
        EventPoint { id: -1, device: PointerDevice::Touch, button: LEFT_BUTTON, pos: Vec2::default(), last_pos: Vec2::default(), press_pos: Vec2::default(), pressure: 1.0, time: 0.0, press_time: 0.0, press_frame: 0.0, velocity: Vec2::default(), accepted: false, covered: false, root: None, exclusive: None, passive: [None; MAX_PASSIVE], passive_count: 0, samples: [(0.0, 0.0, 0.0); SAMPLES], sample_count: 0, sample_next: 0 }
    }
}

impl EventPoint {
    pub fn grabbed_by(&self, h: HandlerId) -> bool {
        self.exclusive == Some(h) || self.passive[..self.passive_count].contains(&Some(h))
    }
    /// px
    pub fn distance_from_press(&self) -> f32 {
        let (dx, dy) = (self.pos.x - self.press_pos.x, self.pos.y - self.press_pos.y);
        (dx * dx + dy * dy).sqrt()
    }
    /// Hears the point from now on, alongside whoever else does.
    pub(crate) fn grab_passive(&mut self, h: HandlerId) {
        if self.grabbed_by(h) || self.passive_count >= MAX_PASSIVE {
            return;
        }
        self.passive[self.passive_count] = Some(h);
        self.passive_count += 1;
    }
    /// Stops hearing it.
    pub(crate) fn ungrab(&mut self, h: HandlerId) {
        if self.exclusive == Some(h) {
            self.exclusive = None;
        }
        let mut keep = 0;
        for i in 0..self.passive_count {
            if self.passive[i] != Some(h) {
                self.passive[keep] = self.passive[i];
                keep += 1;
            }
        }
        for slot in &mut self.passive[keep..self.passive_count] {
            *slot = None;
        }
        self.passive_count = keep;
    }
    /// Every handler holding the point, passive ones first.
    fn holders(&self) -> ([Option<HandlerId>; MAX_PASSIVE + 1], usize) {
        let mut list = [None; MAX_PASSIVE + 1];
        let mut n = 0;
        for h in &self.passive[..self.passive_count] {
            list[n] = *h;
            n += 1;
        }
        if self.exclusive.is_some() {
            list[n] = self.exclusive;
            n += 1;
        }
        (list, n)
    }
}

/// A wheel's notches gathered into whole steps, for a control the wheel steps (a SpinBox,
/// a TabBar, a Tumbler, a slider with a stepSize): a touchpad's come as small parts of a
/// notch, many a second, and are kept in `acc` until they make a whole one; a turn the
/// other way starts over. Answers the whole steps there are now and what is left to keep.
/// One place for what seven controls each wrote out (controls review 2026-12-25c).
pub fn wheel_steps(acc: f64, notches: f64) -> (i32, f64) {
    let mut acc = if (acc > 0.0) != (notches > 0.0) { 0.0 } else { acc };
    acc += notches;
    // (truncation is floor above 0 and ceil below it)
    let n = (if acc > 0.0 { acc + 0.0001 } else { acc - 0.0001 }) as i32;
    (n, acc - f64::from(n))
}

/// How far a point may travel before it is a drag rather than a tap: 8 dp, Android's touch
/// slop.
pub fn drag_threshold(c: &Ctx) -> f32 {
    DRAG_THRESHOLD_DP * c.scale
}

/// The same in dp: `Dil.platform.dragThreshold`, what a control that takes a drag of its
/// own measures it by.
pub const DRAG_THRESHOLD_DP: f32 = 8.0;

// How the velocity is worked out, following Android's VelocityTracker: a least-squares
// polynomial through the samples inside a horizon, and its slope where the finger last was
// -- so a finger that speeds up into the lift is thrown with the speed it lifted at, not
// the average over the window.
/// seconds of history the fit sees
const HORIZON: f64 = 0.1;
/// a gap this long starts the window over
const STOPPED: f64 = 0.04;

/// Fits x(u) = c0 + c1 u + ... through the points by least squares and returns c1, the
/// slope at u = 0. None when the points say nothing -- all at one instant, or too few to
/// fit the degree asked for.
fn fit_slope(u: &[f64], x: &[f64], degree: usize) -> Option<f64> {
    // the moments of u, and of u against x: the normal equations' two sides
    let (mut m, mut b) = ([0.0f64; 5], [0.0f64; 3]);
    for (&ui, &xi) in u.iter().zip(x) {
        let mut p = 1.0;
        for mj in m.iter_mut().take(2 * degree + 1) {
            *mj += p;
            p *= ui;
        }
        p = 1.0;
        for bj in b.iter_mut().take(degree + 1) {
            *bj += p * xi;
            p *= ui;
        }
    }
    if degree <= 1 {
        let det = m[0] * m[2] - m[1] * m[1];
        if det > -1e-12 && det < 1e-12 {
            return None;
        }
        return Some((m[0] * b[1] - m[1] * b[0]) / det);
    }
    // symmetric, so the matrix is the moments read off the anti-diagonals
    let (a00, a01, a02, a11, a12, a22) = (m[0], m[1], m[2], m[2], m[3], m[4]);
    let det = a00 * (a11 * a22 - a12 * a12) - a01 * (a01 * a22 - a12 * a02) + a02 * (a01 * a12 - a11 * a02);
    if det > -1e-12 && det < 1e-12 {
        return None;
    }
    // Cramer's rule for the middle unknown: the second column swapped for b
    let d1 = a00 * (b[1] * a22 - a12 * b[2]) - b[0] * (a01 * a22 - a12 * a02) + a02 * (a01 * b[2] - b[1] * a02);
    Some(d1 / det)
}

fn add_sample(p: &mut EventPoint) {
    // A finger that stopped for this long is a fresh gesture as far as the speed goes:
    // what it did before the pause is not what it was thrown at.
    if p.sample_count > 0 {
        let last = (p.sample_next + SAMPLES - 1) % SAMPLES;
        if p.time - p.samples[last].2 >= STOPPED {
            p.sample_count = 0;
            p.sample_next = 0;
            p.velocity = Vec2::default();
        }
    }
    p.samples[p.sample_next] = (p.pos.x, p.pos.y, p.time);
    p.sample_next = (p.sample_next + 1) % SAMPLES;
    if p.sample_count < SAMPLES {
        p.sample_count += 1;
    }
    // newest first, back to the edge of the horizon
    let (mut u, mut xs, mut ys) = ([0.0f64; SAMPLES], [0.0f64; SAMPLES], [0.0f64; SAMPLES]);
    let mut n = 0;
    for back in 0..p.sample_count {
        let old = p.samples[(p.sample_next + 2 * SAMPLES - 1 - back) % SAMPLES];
        let age = p.time - old.2;
        if age > HORIZON {
            break;
        }
        (u[n], xs[n], ys[n]) = (-age, old.0 as f64, old.1 as f64);
        n += 1;
    }
    p.velocity = Vec2::default();
    if n < 2 {
        return;
    }
    // the window as it actually is, so the fit runs over -1..0
    let span = -u[n - 1];
    if span <= 0.0 {
        return;
    }
    for v in &mut u[..n] {
        *v /= span;
    }
    let degree = (n - 1).min(2);
    let (got_x, got_y) = (fit_slope(&u[..n], &xs[..n], degree), fit_slope(&u[..n], &ys[..n], degree));
    if got_x.is_none() && got_y.is_none() {
        return;
    }
    let (mut vx, mut vy) = (got_x.unwrap_or(0.0), got_y.unwrap_or(0.0));
    // The slope may not point against the way the finger last went. A hand that brakes
    // hard to a stop puts a quadratic through points that bends back past the last one,
    // and its slope there points the other way: a pull down read as a throw up. "Last
    // went" is from the newest sample back to the first one more than a pixel away. A
    // finger that went nowhere in the window has no speed at all.
    let last_way = |v: &[f64]| {
        for i in 1..n {
            if v[0] - v[i] > 1.0 || v[i] - v[0] > 1.0 {
                return v[0] - v[i];
            }
        }
        0.0
    };
    if vx * last_way(&xs) <= 0.0 {
        vx = 0.0;
    }
    if vy * last_way(&ys) <= 0.0 {
        vy = 0.0;
    }
    p.velocity = Vec2::new(if got_x.is_some() { (vx / span) as f32 } else { 0.0 }, if got_y.is_some() { (vy / span) as f32 } else { 0.0 });
}

/// The tree's input state (DIL's globals of dil_input.cpp, and its Session).
#[derive(Debug)]
pub(crate) struct InputState {
    /// the points down right now; a slot whose id is -1 is free
    pub(crate) points: [EventPoint; MAX_POINTS],
    /// scratch for hit testing, kept to avoid an allocation per press
    hits: Vec<HandlerId>,
    /// what the host pushed, waiting for the next frame's routing
    queue: Vec<Queued>,
    /// what handlers fired outside routing, until build() takes it
    fired: std::collections::VecDeque<(Fire, Args)>,
    owners: u32,
    /// Every attached handler that asked to hear a hovering pointer. They are told where
    /// it is whether or not it is over them, so one that was hovered hears that it no
    /// longer is.
    hoverers: Vec<HandlerId>,
    /// Where a pointer that hovers was last seen, and whether it is over the surface at
    /// all. A mouse sends nothing while it rests, but what is under it still changes.
    hover_at: Vec2,
    hover_in: bool,
    /// the root the frame's hover pass went through (hover_follows())
    hover_root: Option<ItemId>,
    /// the shape the pointer should take, from the last hover pass
    cursor: i32,
    /// the keys held as the last event said
    modifiers: i32,
    /// ...as the last one of any session said, and a drag from outside's drop target
    app_modifiers: i32,
    drag_modifiers: Option<i32>,
}

impl Default for InputState {
    fn default() -> InputState {
        InputState { points: [EventPoint::default(); MAX_POINTS], hits: Vec::new(), queue: Vec::new(), fired: std::collections::VecDeque::new(), owners: 0, hoverers: Vec::new(), hover_at: Vec2::default(), hover_in: false, hover_root: None, cursor: 0, modifiers: 0, app_modifiers: 0, drag_modifiers: None }
    }
}

/// What a session keeps while another is the tree's (DIL's input::Session): parked here,
/// swapped in by [`Tree::use_session`].
#[derive(Debug, Default)]
pub(crate) struct Parked {
    queue: Vec<Queued>,
    hover_at: Vec2,
    hover_in: bool,
    hover_root: Option<ItemId>,
    cursor: i32,
    modifiers: i32,
    key_serial: u32,
    key_results: Vec<crate::focus::KeyResult>,
    key_focus: bool,
}

/// A pushed event: a pointer's, or a key.
#[derive(Clone, Debug, PartialEq)]
enum Queued {
    Pointer(InputEvent),
    Key(crate::focus::KeyInput),
    /// a desktop input method's composition (preedit, or text committed) for an editor
    Ime(ItemId, bool, String),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ZPass {
    All,
    Below,
    Above,
}

fn z_of(z: f32) -> f32 {
    if z.is_nan() { 0.0 } else { z }
}

/// What routing tells a handler of a point it holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Hook {
    Move,
    Release,
    Cancel,
    Hold,
}

impl Tree {
    /// Makes `s` the tree's input session: what the push side fills and what is asked of
    /// the modifiers, the cursor and the key results is that session's from now on. A
    /// host enters a window's session before it pushes that window's input or reads its
    /// cursor; routing enters the session of the frame it routes (`Ctx::session`).
    pub fn use_session(&mut self, s: crate::values::SessionId) {
        if s == self.session_active {
            return;
        }
        let mine = Parked {
            queue: std::mem::take(&mut self.input.queue),
            hover_at: self.input.hover_at,
            hover_in: self.input.hover_in,
            hover_root: self.input.hover_root,
            cursor: self.input.cursor,
            modifiers: self.input.modifiers,
            key_serial: self.focus.key_serial,
            key_results: std::mem::take(&mut self.focus.key_results),
            key_focus: self.focus.key_focus,
        };
        let old = self.session_active;
        self.sessions_parked.retain(|(id, _)| *id != old);
        self.sessions_parked.push((old, mine));
        let next = match self.sessions_parked.iter().position(|(id, _)| *id == s) {
            Some(i) => self.sessions_parked.swap_remove(i).1,
            None => Parked { hover_at: Vec2::new(-1.0e9, -1.0e9), ..Parked::default() },
        };
        self.input.queue = next.queue;
        self.input.hover_at = next.hover_at;
        self.input.hover_in = next.hover_in;
        self.input.hover_root = next.hover_root;
        self.input.cursor = next.cursor;
        self.input.modifiers = next.modifiers;
        self.focus.key_serial = next.key_serial;
        self.focus.key_results = next.key_results;
        self.focus.key_focus = next.key_focus;
        self.session_active = s;
    }

    /// The session the tree is in.
    pub fn session(&self) -> crate::values::SessionId {
        self.session_active
    }

    /// A new session's id (DIL's input::new_session).
    pub fn new_session(&mut self) -> crate::values::SessionId {
        self.sessions_made += 1;
        crate::values::SessionId(self.sessions_made)
    }

    /// A session going (its window closed): what it kept goes with it.
    pub fn delete_session(&mut self, s: crate::values::SessionId) {
        if s == crate::values::SessionId::MAIN {
            return;
        }
        if self.session_active == s {
            self.use_session(crate::values::SessionId::MAIN);
        }
        self.sessions_parked.retain(|(id, _)| *id != s);
    }

    /// A number for a component: what its handlers' [`Fire`]s carry, so routing's
    /// dispatch finds the component a callback belongs to.
    pub fn new_owner(&mut self) -> u32 {
        self.input.owners += 1;
        self.input.owners
    }

    /// Puts the handler on `item`, after any it already has.
    pub fn attach_handler(&mut self, item: ItemId, mut h: Handler) -> HandlerId {
        h.parent = Some(item);
        let hovers = h.wants_hover;
        let id = HandlerId(self.handlers.insert(h));
        if let Some(n) = self.nodes.get_mut(item.0) {
            n.handlers.push(id);
        }
        if hovers {
            self.input.hoverers.push(id);
        }
        id
    }

    /// A handler of `item`'s that hit testing does not find on it: whoever draws it over
    /// everything says when a press is on it.
    pub(crate) fn insert_loose_handler(&mut self, item: ItemId, mut h: Handler) -> HandlerId {
        h.parent = Some(item);
        HandlerId(self.handlers.insert(h))
    }

    pub fn handler(&self, h: HandlerId) -> Option<&Handler> {
        self.handlers.get(h.0)
    }

    pub fn handler_mut(&mut self, h: HandlerId) -> Option<&mut Handler> {
        self.handlers.get_mut(h.0)
    }

    fn handler_gone(&mut self, h: HandlerId) {
        rdil_core::vecmap::remove_all(&mut self.input.hoverers, h);
        for p in &mut self.input.points {
            if p.id >= 0 {
                p.ungrab(h);
            }
        }
    }

    /// A handler going away: it lets go of every point, and its item of it.
    pub fn detach_handler(&mut self, h: HandlerId) {
        self.handler_gone(h);
        if let Some(parent) = self.handlers.remove(h.0).and_then(|x| x.parent)
            && let Some(n) = self.nodes.get_mut(parent.0)
        {
            rdil_core::vecmap::remove_all(&mut n.handlers, h);
        }
    }

    /// An item going away takes its handlers with it.
    pub(crate) fn handlers_forget(&mut self, item: ItemId) {
        let Some(n) = self.nodes.get_mut(item.0) else { return };
        for h in std::mem::take(&mut n.handlers) {
            self.handler_gone(h);
            self.handlers.remove(h.0);
        }
    }

    // ---- what a host calls: events wait here until the next frame routes them ----

    pub fn push_input(&mut self, e: InputEvent) {
        self.input.queue.push(Queued::Pointer(e));
    }

    /// A key went down or up: its code and the keys held with it (as numbers), the text
    /// it types if any, whether it is a held key repeating. Answers the event's serial,
    /// which [`Tree::key_results`] names it by.
    pub fn key(&mut self, down: bool, code: i32, modifiers: i32, text: &str, auto_repeat: bool) -> u32 {
        use rdil_core::keys;
        self.focus.key_serial += 1;
        let serial = self.focus.key_serial;
        // a modifier's own press counts itself; its release no longer does
        let bit = match code {
            k if k == keys::Key_Shift => keys::ShiftModifier,
            k if k == keys::Key_Control => keys::ControlModifier,
            k if k == keys::Key_Alt => keys::AltModifier,
            k if k == keys::Key_Meta => keys::MetaModifier,
            _ => 0,
        };
        let held = if bit == 0 { modifiers } else if down { modifiers | bit } else { modifiers & !bit };
        self.input.modifiers = held & !keys::KeypadModifier;
        self.input.app_modifiers = self.input.modifiers;
        self.input.queue.push(Queued::Key(crate::focus::KeyInput { press: down, key: code, modifiers, text: text.to_string(), auto_repeat, serial }));
        serial
    }

    /// The serial the last [`Tree::key`] answered.
    pub fn last_key_serial(&self) -> u32 {
        self.focus.key_serial
    }

    /// A desktop input method's composition for the editor `id` (what an ImeNotice::Show
    /// named): its preedit, drawn inline, or (`commit`) the text it typed, which ends the
    /// preedit. Delivered in the next frame's routing, in order with the keys.
    pub fn ime(&mut self, id: ItemId, commit: bool, text: &str) {
        self.input.queue.push(Queued::Ime(id, commit, text.to_string()));
    }

    pub fn press(&mut self, id: i32, x: f32, y: f32, time: f64) {
        self.push_input(InputEvent { kind: InputKind::Press, id, x, y, time, ..InputEvent::default() });
    }

    pub fn pointer_move(&mut self, id: i32, x: f32, y: f32, time: f64) {
        self.push_input(InputEvent { kind: InputKind::Move, id, x, y, time, ..InputEvent::default() });
    }

    pub fn release(&mut self, id: i32, x: f32, y: f32, time: f64) {
        self.push_input(InputEvent { kind: InputKind::Release, id, x, y, time, ..InputEvent::default() });
    }

    pub fn cancel_input(&mut self, time: f64) {
        self.push_input(InputEvent { kind: InputKind::Cancel, time, ..InputEvent::default() });
    }

    /// A pointer that hovers is at a point.
    pub fn hover(&mut self, x: f32, y: f32, time: f64) {
        self.push_input(InputEvent { kind: InputKind::Hover, device: PointerDevice::Mouse, x, y, time, ..InputEvent::default() });
    }

    /// ...and has left the surface.
    pub fn leave(&mut self, time: f64) {
        self.push_input(InputEvent { kind: InputKind::Leave, device: PointerDevice::Mouse, x: -1.0e9, y: -1.0e9, time, ..InputEvent::default() });
    }

    /// A wheel turned: `dx`, `dy` in notches, with the keys held as it turned.
    pub fn wheel(&mut self, x: f32, y: f32, dx: f32, dy: f32, time: f64) {
        let modifiers = self.input.modifiers;
        self.push_input(InputEvent { kind: InputKind::Wheel, device: PointerDevice::Mouse, x, y, wheel_x: dx, wheel_y: dy, modifiers, time, ..InputEvent::default() });
    }

    /// The keys held (modifier bits), for what asks outside a key event.
    pub fn held_modifiers(&self) -> i32 {
        self.input.modifiers
    }
    /// The modifier keys held, whichever window of the app heard of them last (each window has
    /// a session of its own, and `held_modifiers` is the one in place's): what code that is no
    /// window's asks -- a file manager deciding whether a drop copies or moves. While another
    /// app's drag is over a window of the app, or has just been let go there, it is the drop
    /// target's word instead: the app has not the keyboard then, and no key reaches it.
    pub fn held_modifiers_app(&self) -> i32 {
        self.input.drag_modifiers.unwrap_or(self.input.app_modifiers)
    }
    /// The drop target's word on the keys held; None: no drag says.
    pub fn set_drag_modifiers(&mut self, modifiers: Option<i32>) {
        self.input.drag_modifiers = modifiers.map(|m| m & !rdil_core::keys::KeypadModifier);
    }

    pub fn set_held_modifiers(&mut self, modifiers: i32) {
        self.input.modifiers = modifiers & !0x2000_0000; // the keypad bit aside
        self.input.app_modifiers = self.input.modifiers;
    }

    /// The shape the pointer should take, as the last hover pass left it (Dil.CursorShape's
    /// numbers; 0 is the arrow).
    pub fn cursor_shape(&self) -> i32 {
        self.input.cursor
    }

    /// A point that is down right now.
    pub fn point_by_id(&self, id: i32) -> Option<&EventPoint> {
        if id < 0 {
            return None;
        }
        self.input.points.iter().find(|p| p.id == id)
    }

    /// Something fired outside routing: build() takes it.
    pub(crate) fn fire_later(&mut self, f: Option<Fire>, args: Args) {
        if let Some(f) = f {
            self.input.fired.push_back((f, args));
        }
    }

    /// What fired outside routing since the last call, oldest first.
    pub fn take_fired(&mut self) -> Option<(Fire, Args)> {
        self.input.fired.pop_front()
    }

    // ---- hit testing ----

    /// `p` already in the item's own coordinates, which is what hit testing hands down.
    pub(crate) fn handler_contains_local(&self, h: HandlerId, p: Vec2) -> bool {
        let Some(hd) = self.handlers.get(h.0) else { return false };
        let Some(f) = hd.parent.and_then(|it| self.nodes.get(it.0)).map(|n| n.frame) else { return false };
        let m = hd.margin;
        p.x >= f.x - m && p.x < f.x + f.w + m && p.y >= f.y - m && p.y < f.y + f.h + m
    }

    /// `p` in screen coordinates, which is what an event carries: an item under a
    /// transform is asked about the point brought back into its own space.
    pub(crate) fn handler_contains(&self, h: HandlerId, p: Vec2) -> bool {
        let Some(parent) = self.handlers.get(h.0).and_then(|hd| hd.parent) else { return false };
        self.handler_contains_local(h, self.to_local(parent, p))
    }

    /// A screen point in the px of the handler's item, from the item's corner.
    pub(crate) fn handler_local(&self, h: HandlerId, p: Vec2) -> Vec2 {
        let Some(parent) = self.handlers.get(h.0).and_then(|hd| hd.parent) else { return p };
        let l = self.to_local(parent, p);
        let f = self.frame(parent);
        Vec2::new(l.x - f.x, l.y - f.y)
    }

    fn hit_self(&self, id: ItemId, p: Vec2, out: &mut Vec<HandlerId>) {
        let Some(n) = self.nodes.get(id.0) else { return };
        for &h in &n.handlers {
            if self.handlers.get(h.0).is_some_and(|hd| hd.enabled) && self.handler_contains_local(h, p) {
                out.push(h);
            }
        }
    }

    /// The handlers under `p`, topmost first, of `id` and what it holds.
    pub fn hit_at(&self, id: ItemId, mut p: Vec2, out: &mut Vec<HandlerId>) {
        let Some(n) = self.nodes.get(id.0) else { return };
        // nothing is painted at all at opacity 0, so nothing there can be pressed either
        if n.opacity <= 0.0 {
            return;
        }
        if self.transformed(id) {
            // flattened to nothing: there is no "on it" left
            if self.projective(id) {
                let Some(q) = self.unproject(id, p) else { return };
                p = q;
            } else {
                let Some(inv) = self.local_transform(id).invert() else { return };
                p = inv.map(p);
            }
        }
        self.hit(id, p, out);
    }

    fn hit(&self, id: ItemId, p: Vec2, out: &mut Vec<HandlerId>) {
        let Some(n) = self.nodes.get(id.0) else { return };
        if !n.laid_out() || !n.enabled {
            return;
        }
        let frame: Rect = n.frame;
        // containsMode: Shape.FillContains
        if matches!(n.kind, Kind::Shape(..)) && self.shape_misses(id, p) {
            return;
        }
        match &n.kind {
            Kind::Text(_) | Kind::TextInput(_) => self.hit_self(id, p, out),
            Kind::ScrollBar(_) => {
                if self.bar_hittable(id) {
                    self.hit_self(id, p, out);
                }
            }
            Kind::StackLayout(s) => {
                if (!s.clip || frame.contains(p))
                    && let Some(shown) = self.stack_current(id)
                {
                    self.hit_at(shown, p, out);
                }
                self.hit_self(id, p, out);
            }
            Kind::Flickable(..) => {
                // a view that clips takes nothing outside itself, its own handlers included
                if self.clips(id) && !frame.contains(p) {
                    return;
                }
                if n.has_view_clip_rect && !n.view_clip_rect.contains(p) {
                    return;
                }
                // the bars sit over the content, so they are asked first
                if let Some(f) = self.flickable(id) {
                    for bar in [f.bar_v, f.bar_h].into_iter().flatten() {
                        if !self.bar_is_standalone(bar) {
                            self.hit_at(bar, p, out);
                        }
                    }
                }
                self.hit_children(id, p, out, ZPass::All);
                self.hit_self(id, p, out);
            }
            _ => {
                // A child can reach outside an item that does not clip, and what the
                // finger landed on there is still that child, so the children are asked
                // first wherever the press is. A clipped one shows nothing outside, and
                // takes nothing there either.
                let inside = !self.clips(id) || frame.contains(p);
                let below = inside && n.kids().iter().any(|&k| self.nodes.get(k.0).is_some_and(|k| z_of(k.z) < 0.0));
                if inside {
                    self.hit_children(id, p, out, if below { ZPass::Above } else { ZPass::All });
                }
                self.hit_self(id, p, out);
                if below {
                    self.hit_children(id, p, out, ZPass::Below);
                }
            }
        }
    }

    /// Top down: the last child painted is the one on top.
    fn hit_children(&self, id: ItemId, p: Vec2, out: &mut Vec<HandlerId>, pass: ZPass) {
        let Some(n) = self.nodes.get(id.0) else { return };
        let kids = n.kids();
        let z = |k: ItemId| self.nodes.get(k.0).map_or(0.0, |k| k.z);
        if !kids.iter().any(|&k| z(k) != 0.0) {
            if pass == ZPass::Below {
                return;
            }
            for &k in kids.iter().rev() {
                if self.toolbar_shows(id, k) {
                    self.hit_at(k, p, out);
                }
            }
            return;
        }
        let mut order: Vec<(f32, ItemId)> = kids.iter().map(|&k| (z_of(z(k)), k)).collect();
        if !order.windows(2).all(|w| w[0].0 <= w[1].0) {
            order.sort_by(|a, b| a.0.total_cmp(&b.0));
        }
        for &(zk, k) in order.iter().rev() {
            if (pass == ZPass::All || ((zk < 0.0) == (pass == ZPass::Below))) && self.toolbar_shows(id, k) {
                self.hit_at(k, p, out);
            }
        }
    }

    /// Whether `outer` is `inner` or holds it, however deep.
    pub(crate) fn holds(&self, outer: Option<ItemId>, inner: Option<ItemId>) -> bool {
        let mut at = inner;
        while let Some(it) = at {
            if Some(it) == outer {
                return true;
            }
            at = self.nodes.get(it.0).and_then(|n| n.parent);
        }
        false
    }

    /// Whether a mouse button is down and something has taken it for itself: no one else
    /// is hovered meanwhile.
    fn mouse_taken(&self) -> bool {
        self.input.points.iter().any(|p| p.id >= 0 && p.device == PointerDevice::Mouse && p.exclusive.is_some())
    }

    /// What a pointer hovering at `at` is over: the handlers under it from the top down,
    /// until one that keeps the hover to itself -- past it only its own item's and those
    /// of the items holding it. `hits` is what hit testing made ([`hits_at`]).
    fn hovered_at(&self, hits: &[HandlerId], over: &mut Vec<HandlerId>) {
        let mut blocker: Option<ItemId> = None;
        for &h in hits {
            let Some(hd) = self.handlers.get(h.0) else { continue };
            if !hd.wants_hover || !hd.enabled {
                continue;
            }
            if blocker.is_some() && !self.holds(hd.parent, blocker) {
                continue;
            }
            over.push(h);
            if blocker.is_none() && hd.blocks_hover() {
                blocker = hd.parent;
            }
        }
    }

}

/// What is under `at` for a pointer that is not pressing: what is drawn above the tree
/// first, and the tree only when no popup took or keeps it.
fn hits_at(cx: &mut Cx, root: ItemId, at: Vec2, hits: &mut Vec<HandlerId>) {
    hits.clear();
    // an editor's handles and bar are over everything
    let mut roots = vec![root];
    roots.extend(overlay::contents(cx));
    if let Some(h) = cx.tree.text_touch_at(&roots, at) {
        hits.push(h);
        return;
    }
    cx.tree.view_swap_all(); // items on a view transition are hit as they are shown
    if overlay::hit(cx, at, hits).is_none() && !overlay::blocks(cx, at) {
        cx.tree.hit_at(root, at, hits);
    }
    cx.tree.view_swap_all();
}

/// The hover pass of a frame is routed against the frame before: what this frame then
/// moved under a pointer at rest -- a page slid in, a list come to a stop -- is told in
/// the next frame's pass, and a host that sleeps until asked drew none. So the frame,
/// once laid out and painted, looks at what the pointer is over now and asks for that
/// frame when it is not what the pass told. A host calls it after a root is built.
pub fn hover_follows(cx: &mut Cx) {
    let Some(root) = cx.tree.input.hover_root.take() else { return };
    if !cx.tree.input.hover_in || cx.tree.mouse_taken() {
        return;
    }
    let (mut hits, mut over) = (std::mem::take(&mut cx.tree.input.hits), Vec::new());
    hits_at(cx, root, cx.tree.input.hover_at, &mut hits);
    let t = &mut cx.tree;
    t.hovered_at(&hits, &mut over);
    t.input.hits = hits;
    let moved = over.iter().any(|&h| t.handlers.get(h.0).is_some_and(|hd| !hd.hover_told)) || t.input.hoverers.iter().any(|&h| t.handlers.get(h.0).is_some_and(|hd| hd.hover_told) && !over.contains(&h));
    if moved {
        t.want_next_frame();
    }
}

// ---- grabs ----

/// Makes the point handler `h`'s alone, if whoever has it lets go. Every other handler
/// that was listening, filters apart, is canceled.
pub(crate) fn grab_exclusive(cx: &mut Cx, d: Dispatch<'_>, h: HandlerId, c: &Ctx, pi: usize) -> bool {
    if cx.tree.input.points[pi].exclusive == Some(h) {
        return true;
    }
    let Some(me) = cx.tree.handlers.get(h.0).cloned() else { return false };
    let old = cx.tree.input.points[pi].exclusive;
    if let Some((oid, o)) = old.and_then(|o| cx.tree.handlers.get(o.0).map(|x| (o, x))) {
        // The holder is asked with the point it is about: its answer may depend on where
        // the point has got to (a MouseArea that is dragging its target with it).
        let yields = match &o.what {
            What::Area(a) => crate::mousearea::yields_point(&cx.tree, oid, a, c, &cx.tree.input.points[pi]),
            What::Flick(x) => x.approves_takeover(me.kind),
            What::BarGrab(g) => g.approves_takeover(),
            What::Path(_) => crate::pathview::approves_takeover(&cx.tree, o.parent),
            What::Edit(_) => !crate::textinput::keeps_point(&cx.tree, o) && o.approves_takeover(&me),
            _ => o.approves_takeover(&me),
        };
        if !me.may_take_from(o) || !yields {
            return false;
        }
    }
    let mut dropped: Vec<HandlerId> = old.into_iter().collect();
    let p = cx.tree.input.points[pi];
    let mut kept = [None; MAX_PASSIVE];
    let mut keep = 0;
    for other in p.passive[..p.passive_count].iter().flatten().copied() {
        if other == h {
            continue;
        }
        let Some(o) = cx.tree.handlers.get(other.0) else { continue };
        // A pinch keeps watching too: it needs both fingers to decide. And so does a drag,
        // whose whole arrangement is to watch passively until the point has moved past the
        // threshold and only then take it.
        //
        // A tap keeps watching too, unless what takes the point is its own item or one
        // around it: a MouseArea or a TapHandler underneath that accepts the press does
        // not swallow the tap of a button drawn over it, where both hear the
        // release. What does cancel it is an ancestor taking the gesture over -- a list
        // that a press caught coasting -- or another handler on its item. A plain
        // MouseArea around it is no such thing, nor is a TapHandler on something around
        // it, which takes the point as it goes down and never later.
        let around = cx.tree.holds(me.parent, o.parent);
        let only_an_area = around && me.parent != o.parent && !me.filters && (me.item_like || me.kind == HandlerKind::Tap);
        let unrelated_tap = o.kind == HandlerKind::Tap && (!around || only_an_area);
        if o.filters || o.kind == HandlerKind::Pinch || o.kind == HandlerKind::Drag || unrelated_tap {
            kept[keep] = Some(other);
            keep += 1;
        } else {
            dropped.push(other);
        }
    }
    let p = &mut cx.tree.input.points[pi];
    p.passive = kept;
    p.passive_count = keep;
    p.exclusive = Some(h);
    p.accepted = true;
    for x in dropped {
        handler_hook(cx, d, x, c, pi, Hook::Cancel);
    }
    true
}

// ---- what routing calls, by the kind of handler ----

// (each arm behind its kind's flag: see `made`)
fn handler_press(cx: &mut Cx, d: Dispatch<'_>, h: HandlerId, c: &Ctx, pi: usize) {
    use crate::{pathview::PathGrip, scrollbar::BarGrab, tableview::TableHand, textinput::EditPart, textlink::TextLinkTap, touch::MultiPointTouchArea as Touch};
    match cx.tree.handlers.get(h.0).map(|hd| &hd.what) {
        Some(What::Tap(_)) if made::<TapHandler>() => crate::tap::press(cx, d, h, c, pi),
        Some(What::Drag(_)) if made::<DragHandler>() => crate::drag::press(cx, h, pi),
        Some(What::Area(_)) if made::<MouseArea>() => crate::mousearea::press(cx, d, h, c, pi),
        Some(What::Pinch(_)) if made::<PinchHandler>() => crate::pinch::press(cx, d, h, c, pi),
        Some(What::Flick(_)) if made::<crate::flick::FlickHandler>() => crate::flick::press(cx, d, h, c, pi),
        Some(What::BarGrab(_)) if made::<BarGrab>() => crate::scrollbar::press(cx, d, h, c, pi),
        Some(What::Touch(_)) if made::<Touch>() => crate::touch::press(cx, d, h, c, pi),
        Some(What::Edit(_)) if made::<EditPart>() => crate::textinput::press(cx, d, h, c, pi),
        Some(What::Link(_)) if made::<TextLinkTap>() => crate::textlink::press(cx, d, h, c, pi),
        Some(What::Table(_)) if made::<TableHand>() => crate::tableview::press(cx, d, h, c, pi),
        Some(What::Path(_)) if made::<PathGrip>() => crate::pathview::press(cx, d, h, c, pi),
        _ => {}
    }
}

pub(crate) fn handler_hook(cx: &mut Cx, d: Dispatch<'_>, h: HandlerId, c: &Ctx, pi: usize, hook: Hook) {
    use crate::{pathview::PathGrip, scrollbar::BarGrab, tableview::TableHand, textinput::EditPart, textlink::TextLinkTap, touch::MultiPointTouchArea as Touch};
    match cx.tree.handlers.get(h.0).map(|hd| &hd.what) {
        Some(What::Tap(_)) if made::<TapHandler>() => crate::tap::hook(cx, d, h, c, pi, hook),
        Some(What::Drag(_)) if made::<DragHandler>() => crate::drag::hook(cx, d, h, c, pi, hook),
        Some(What::Area(_)) if made::<MouseArea>() => crate::mousearea::hook(cx, d, h, c, pi, hook),
        Some(What::Pinch(_)) if made::<PinchHandler>() => crate::pinch::hook(cx, d, h, c, pi, hook),
        Some(What::Flick(_)) if made::<crate::flick::FlickHandler>() => crate::flick::hook(cx, d, h, c, pi, hook),
        Some(What::BarGrab(_)) if made::<BarGrab>() => crate::scrollbar::hook(cx, h, pi, hook),
        Some(What::Touch(_)) if made::<Touch>() => crate::touch::hook(cx, d, h, c, pi, hook),
        Some(What::Edit(_)) if made::<EditPart>() => crate::textinput::hook(cx, d, h, c, pi, hook),
        Some(What::Link(_)) if made::<TextLinkTap>() => crate::textlink::hook(cx, d, h, c, pi, hook),
        Some(What::Table(_)) if made::<TableHand>() => crate::tableview::hook(cx, d, h, c, pi, hook),
        Some(What::Path(_)) if made::<PathGrip>() => crate::pathview::hook(cx, d, h, c, pi, hook),
        _ => {}
    }
}

/// A wheel over the item. True when it was used, which stops it there.
fn handler_wheel(cx: &mut Cx, d: Dispatch<'_>, h: HandlerId, c: &Ctx, e: &InputEvent) -> bool {
    match cx.tree.handlers.get(h.0).map(|hd| &hd.what) {
        Some(What::Wheel(_)) => crate::wheel::wheel(cx, d, h, c, e),
        Some(What::Area(_)) if made::<MouseArea>() => crate::mousearea::wheel(cx, d, h, c, e),
        Some(What::Flick(_)) if made::<crate::flick::FlickHandler>() => crate::flick::wheel(cx, h, c, e),
        _ => false,
    }
}

/// Where a hovering pointer is, and whether it is over this handler.
fn handler_hover(cx: &mut Cx, d: Dispatch<'_>, h: HandlerId, at: Vec2, inside: bool) {
    match cx.tree.handlers.get(h.0).map(|hd| &hd.what) {
        Some(What::Hover(_)) => crate::wheel::hover(cx, d, h, at, inside),
        Some(What::Area(_)) if made::<MouseArea>() => crate::mousearea::hover(cx, d, h, at, inside),
        Some(What::BarGrab(_)) if made::<crate::scrollbar::BarGrab>() => crate::scrollbar::hover(cx, h, inside),
        _ => {}
    }
}

/// Every handler holding the point, passive ones first. A snapshot, because a handler may
/// grab or let go while it is being told.
fn deliver(cx: &mut Cx, d: Dispatch<'_>, c: &Ctx, pi: usize, hook: Hook) {
    let (list, n) = cx.tree.input.points[pi].holders();
    for h in list[..n].iter().flatten().copied() {
        if cx.tree.input.points[pi].grabbed_by(h) {
            handler_hook(cx, d, h, c, pi, hook);
        }
    }
}

fn cancel_point(cx: &mut Cx, d: Dispatch<'_>, c: &Ctx, pi: usize) {
    deliver(cx, d, c, pi, Hook::Cancel);
    cx.tree.input.points[pi] = EventPoint::default();
}

fn find_point(t: &Tree, id: i32) -> Option<usize> {
    t.input.points.iter().position(|p| p.id == id)
}

/// A mouse is where its last event of any kind put it: a button held down used to leave
/// the hovering position where the press began.
fn mouse_is_at(t: &mut Tree, e: &InputEvent) {
    if e.device == PointerDevice::Mouse {
        t.input.hover_at = Vec2::new(e.x, e.y);
        t.input.hover_in = true;
    }
}

fn press(cx: &mut Cx, d: Dispatch<'_>, c: &Ctx, root: ItemId, e: &InputEvent) {
    mouse_is_at(&mut cx.tree, e);
    // the live inspector's Pick takes the press: the app never hears it (DIL's press filter)
    if crate::inspect::press_filter(cx, root, e.x, e.y) {
        return;
    }
    // a point that is still down was never released: it is over
    if let Some(stale) = find_point(&cx.tree, e.id) {
        cancel_point(cx, d, c, stale);
    }
    let Some(pi) = find_point(&cx.tree, -1) else { return }; // more fingers than anything listens to
    {
        let p = &mut cx.tree.input.points[pi];
        *p = EventPoint { id: e.id, device: e.device, button: e.button, pos: Vec2::new(e.x, e.y), last_pos: Vec2::new(e.x, e.y), press_pos: Vec2::new(e.x, e.y), pressure: e.pressure, time: e.time, press_time: e.time, press_frame: c.time, root: Some(root), ..EventPoint::default() };
        add_sample(p);
    }
    // an editor's handles and bar are over everything
    let at = Vec2::new(e.x, e.y);
    let mut roots = vec![root];
    roots.extend(overlay::contents(cx));
    let touch = cx.tree.text_touch_press(&roots, at);
    // What is drawn above everything hears the press first; a press it does not take
    // closes what it has open. Whether the tree beneath hears it at all is decided before
    // that, so the press that closes a modal popup is not then delivered under it.
    let mut hits = std::mem::take(&mut cx.tree.input.hits);
    hits.clear();
    let blocked = overlay::blocks(cx, at);
    cx.tree.view_swap_all(); // items on a view transition are hit as they are shown
    let top = overlay::hit(cx, at, &mut hits);
    cx.tree.view_swap_all();
    let mut spent = false;
    if touch.is_none() {
        match top {
            None => spent = overlay::pressed_elsewhere(cx, at, &mut *d),
            // a popup above the one hit closed, and the press was its closing and nothing
            // else: no one hears it
            Some(layer) => {
                if overlay::pressed_elsewhere_above(cx, at, layer, &mut *d) {
                    spent = true;
                    hits.clear();
                }
            }
        }
    }
    if !blocked && !spent {
        cx.tree.view_swap_all();
        cx.tree.hit_at(root, at, &mut hits);
        cx.tree.view_swap_all();
    }
    if let Some(h) = touch {
        hits.insert(0, h);
    }
    // Top down, an item's handlers together. Once an item has taken the press, only
    // filters beneath it still hear it.
    let mut taken = false;
    for i in 0..hits.len() {
        let h = hits[i];
        let Some(hd) = cx.tree.handlers.get(h.0) else { continue };
        let parent = hd.parent;
        // (an editor's handle is on no item: what it takes, the editor beneath does not hear)
        let last_of_item = Some(h) == touch || i + 1 == hits.len() || cx.tree.handlers.get(hits[i + 1].0).and_then(|n| n.parent) != parent;
        let p = cx.tree.input.points[pi];
        if hd.hears(e) && (!taken || hd.filters || (p.covered && hd.kind == HandlerKind::Pinch)) {
            handler_press(cx, d, h, c, pi);
        }
        let p = cx.tree.input.points[pi];
        if last_of_item && (p.accepted || p.exclusive.is_some()) {
            taken = true;
        }
    }
    cx.tree.input.hits = hits;
    let p = &mut cx.tree.input.points[pi];
    if p.exclusive.is_none() && p.passive_count == 0 {
        *p = EventPoint::default();
    }
}

fn move_or_release(cx: &mut Cx, d: Dispatch<'_>, c: &Ctx, root: ItemId, e: &InputEvent, release: bool) {
    mouse_is_at(&mut cx.tree, e);
    let mut found = find_point(&cx.tree, e.id);
    // A mouse moving with a button down that nothing took for itself still hovers what it
    // passes over.
    if !release && e.device == PointerDevice::Mouse && found.is_none_or(|pi| cx.tree.input.points[pi].exclusive.is_none()) {
        let over = InputEvent { kind: InputKind::Hover, ..*e };
        hover(cx, d, c, root, &over);
        found = find_point(&cx.tree, e.id); // a handler told so may have ended the point
    }
    let Some(pi) = found else { return }; // its press was not ours, or nothing wanted it
    {
        let p = &mut cx.tree.input.points[pi];
        p.last_pos = p.pos;
        p.pos = Vec2::new(e.x, e.y);
        p.pressure = e.pressure;
        p.time = e.time;
        add_sample(p);
    }
    if !release {
        deliver(cx, d, c, pi, Hook::Move);
        return;
    }
    deliver(cx, d, c, pi, Hook::Release);
    cx.tree.input.points[pi] = EventPoint::default();
}

/// The shape a handler names where the pointer is, -1 for none: its own cursorShape, or
/// what its kind works out from the place -- a field's I-beam, the hand over a link, a
/// table header's resize arrows on an edge.
fn cursor_at(cx: &Cx, c: &Ctx, h: HandlerId, at: Vec2) -> i32 {
    let Some(hd) = cx.tree.handlers.get(h.0) else { return -1 };
    if !hd.enabled {
        return -1;
    }
    let own = hd.cursor();
    if own >= 0 {
        return own;
    }
    match &hd.what {
        What::Edit(part) if made::<crate::textinput::EditPart>() => crate::textinput::cursor_at(&cx.tree, hd, *part, at),
        What::Link(_) if made::<crate::textlink::TextLinkTap>() => crate::textlink::cursor_at(&cx.tree, hd, at),
        What::Table(hand) if made::<crate::tableview::TableHand>() => crate::tableview::cursor_at(cx, c, hd, hand, at),
        _ => -1,
    }
}

fn hover(cx: &mut Cx, d: Dispatch<'_>, c: &Ctx, root: ItemId, e: &InputEvent) {
    let leaving = e.kind == InputKind::Leave;
    let at = Vec2::new(e.x, e.y);
    cx.tree.input.hover_at = at;
    cx.tree.input.hover_in = !leaving;
    cx.tree.input.hover_root = if leaving { None } else { Some(root) };

    let (mut hits, mut over) = (std::mem::take(&mut cx.tree.input.hits), Vec::new());
    if leaving {
        hits.clear();
    } else {
        hits_at(cx, root, at, &mut hits);
    }
    cx.tree.hovered_at(&hits, &mut over);

    // The shape: the topmost handler under the pointer that names one. One that names
    // none lets those beneath show theirs, hover-enabled or not.
    cx.tree.input.cursor = 0;
    if !leaving {
        for &h in &hits {
            let shape = cursor_at(cx, c, h, at);
            if shape >= 0 {
                cx.tree.input.cursor = shape;
                break;
            }
        }
    }
    cx.tree.input.hits = hits;

    // Those the pointer has left hear so first, in the order they were hovered in (top
    // down), and only then those it is over, top down too: the order, and the one
    // `onExited: { hovered = -1 }` beside `onEntered: { hovered = index }` needs.
    for &h in &over {
        if let Some(hd) = cx.tree.handlers.get_mut(h.0) {
            hd.hover_mark = true;
        }
    }
    let all: Vec<HandlerId> = cx.tree.input.hoverers.clone();
    let state = |t: &Tree, h: HandlerId| t.handlers.get(h.0).map_or((true, -1), |hd| (hd.hover_mark, hd.hover_rank));
    let mut listeners: Vec<HandlerId> = all.iter().copied().filter(|&h| matches!(state(&cx.tree, h), (false, r) if r >= 0)).collect();
    listeners.sort_by_key(|&h| state(&cx.tree, h).1); // (stable)
    let left = listeners.len();
    listeners.extend(over.iter().copied());
    listeners.extend(all.iter().copied().filter(|&h| matches!(state(&cx.tree, h), (false, r) if r < 0)));
    for (i, &h) in listeners.iter().enumerate() {
        if let Some(hd) = cx.tree.handlers.get_mut(h.0) {
            hd.hover_rank = if i >= left && i < left + over.len() { (i - left) as i32 } else { -1 };
        }
    }
    for &h in &over {
        if let Some(hd) = cx.tree.handlers.get_mut(h.0) {
            hd.hover_mark = false;
        }
    }

    for (i, &h) in listeners.iter().enumerate() {
        let Some(hd) = cx.tree.handlers.get(h.0) else { continue };
        // In the handler's own coordinates, so one inside a turned item reports a point
        // that means something there.
        let local = hd.parent.map_or(at, |p| cx.tree.to_local(p, at));
        let inside = i >= left && i < left + over.len() && hd.enabled;
        if let Some(hd) = cx.tree.handlers.get_mut(h.0) {
            hd.hover_told = inside;
        }
        handler_hover(cx, d, h, local, inside);
    }
}

fn wheel(cx: &mut Cx, d: Dispatch<'_>, c: &Ctx, root: ItemId, e: &InputEvent) {
    // what is drawn above the tree takes the wheel too, and a modal popup keeps it from
    // what it covers
    let mut hits = std::mem::take(&mut cx.tree.input.hits);
    hits_at(cx, root, Vec2::new(e.x, e.y), &mut hits);
    let parent_of = |t: &Tree, h: HandlerId| t.handlers.get(h.0).and_then(|hd| hd.parent);
    // An item's own filtering handler -- a Flickable's scrolling -- hears the wheel after
    // the item's other handlers: a WheelHandler written inside a Flickable sits on
    // its content item, beneath it, and takes the wheel first.
    let mut i = 0;
    'all: while i < hits.len() {
        let mut end = i + 1;
        while end < hits.len() && parent_of(&cx.tree, hits[end]) == parent_of(&cx.tree, hits[i]) {
            end += 1;
        }
        for filters in [false, true] {
            for &h in &hits[i..end] {
                let wanted = cx.tree.handlers.get(h.0).is_some_and(|hd| hd.filters == filters && hd.enabled);
                if wanted && handler_wheel(cx, d, h, c, e) {
                    break 'all;
                }
            }
        }
        i = end;
    }
    cx.tree.input.hits = hits;
}

/// A handler whose item was disabled while it holds a point lets go of it, as with the
/// grab from an item that stops being enabled: its press is cancelled, not left to run on.
/// And from one that stops being visible.
fn drop_disabled(cx: &mut Cx, d: Dispatch<'_>, c: &Ctx, pi: usize) {
    let (list, n) = cx.tree.input.points[pi].holders();
    for h in list[..n].iter().flatten().copied() {
        let Some(hd) = cx.tree.handlers.get(h.0) else { continue };
        let live = hd.enabled && hd.parent.is_none_or(|it| cx.tree.effective_enabled(it) && cx.tree.effective_visible(it));
        if !cx.tree.input.points[pi].grabbed_by(h) || live {
            continue;
        }
        handler_hook(cx, d, h, c, pi, Hook::Cancel);
        cx.tree.input.points[pi].ungrab(h);
    }
}

/// Routes the frame's events through the tree under `root`. Every generated build() calls
/// it first, before anything recomputes; `dispatch` is handed what the handlers fire.
pub fn route_input(cx: &mut Cx, c: &Ctx, root: ItemId, d: Dispatch<'_>) {
    // the top of the frame: an Automatic drag goes out to the host, and what fired
    // outside a frame (the host's word on such a drag) reaches the screen
    cx.tree.use_session(c.session);
    cx.tree.drag_frame_start();
    cx.tree.timers.frame_time = c.time;
    while let Some((f, mut args)) = cx.tree.take_fired() {
        d(cx, f, &mut args);
    }
    // the user closed the app's window since the last frame: its onClosing has its say
    crate::app_window::run_close_request(cx, d);
    let events = std::mem::take(&mut cx.tree.input.queue);
    let mut hovered_this_frame = false;
    cx.tree.input.hover_root = None;
    cx.tree.focus.key_results.clear();
    for q in &events {
        let e = match q {
            Queued::Pointer(e) => e,
            Queued::Key(k) => {
                if k.press {
                    cx.tree.set_keyboard_navigation(true);
                }
                crate::focus::deliver(cx, d, c, root, k);
                continue;
            }
            Queued::Ime(id, commit, text) => {
                if *commit {
                    cx.tree.ime_preedit(*id, "");
                    if !text.is_empty() {
                        crate::textinput::ime_commit(cx, d, *id, text);
                    }
                } else {
                    cx.tree.ime_preedit(*id, text);
                }
                continue;
            }
        };
        hovered_this_frame = hovered_this_frame || matches!(e.kind, InputKind::Hover | InputKind::Leave);
        match e.kind {
            InputKind::Press => {
                cx.tree.set_keyboard_navigation(false);
                cx.tree.pointer_dispatch(true);
                press(cx, d, c, root, e);
                cx.tree.pointer_dispatch(false);
            }
            InputKind::Move => {
                cx.tree.pointer_dispatch(true);
                move_or_release(cx, d, c, root, e, false);
                cx.tree.pointer_dispatch(false);
            }
            InputKind::Release => {
                cx.tree.pointer_dispatch(true);
                move_or_release(cx, d, c, root, e, true);
                cx.tree.pointer_dispatch(false);
            }
            InputKind::Wheel => wheel(cx, d, c, root, e),
            InputKind::Hover | InputKind::Leave => hover(cx, d, c, root, e),
            InputKind::Cancel => {
                // This tree's points: the points are one table for every root. A point
                // nobody holds goes whoever asks.
                for pi in 0..MAX_POINTS {
                    let p = cx.tree.input.points[pi];
                    if p.id >= 0 && (p.root.is_none() || p.root == Some(root) || (p.exclusive.is_none() && p.passive_count == 0)) {
                        cancel_point(cx, d, c, pi);
                    }
                }
            }
        }
    }
    // A pointer that hovers and has not moved still has to be told where it is: what is
    // under it changes as the screen is laid out, so an item that slid under the cursor is
    // hovered without the cursor doing anything.
    if cx.tree.input.hover_in && !hovered_this_frame && !cx.tree.mouse_taken() {
        let again = InputEvent { kind: InputKind::Hover, x: cx.tree.input.hover_at.x, y: cx.tree.input.hover_at.y, ..InputEvent::default() };
        hover(cx, d, c, root, &again);
    }
    for pi in 0..MAX_POINTS {
        let p = cx.tree.input.points[pi];
        if p.id >= 0 && (p.root.is_none() || p.root == Some(root)) {
            drop_disabled(cx, d, c, pi);
            deliver(cx, d, c, pi, Hook::Hold);
        }
    }
    crate::textinput::settle(cx, d, root);
    cx.tree.focus.key_focus = cx.tree.focus_settle(root) || overlay::key_root(cx).is_some();
    // (its room is kept for the next frame's events)
    let mut events = events;
    events.clear();
    if cx.tree.input.queue.is_empty() {
        cx.tree.input.queue = events;
    }
}

/// Where the mouse is in the window these frames are drawn in, in its pixels; None when
/// there is none over it (a touch screen, the pointer elsewhere). What a menu popped up
/// "at the cursor" asks.
pub fn mouse_at(cx: &Cx) -> Option<Vec2> {
    cx.tree.input.hover_in.then_some(cx.tree.input.hover_at)
}
