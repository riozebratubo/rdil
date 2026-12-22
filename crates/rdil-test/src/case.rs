//! `TestCase` written in DIL (dil_test_case.h / .cpp).
//!
//! ```text
//!     // counter.test.dil
//!     CounterTest : TestCase {
//!         Counter { id: c }
//!         function test_tap() {
//!             tap("#c/incButton")
//!             compare(c.count, 1)
//!         }
//!     }
//! ```
//!
//! rdilc gives the generated type a [`TestCaseState`] and compiles `verify` / `compare` /
//! `tap` / ... -- built-in functions that only exist inside a function of a TestCase --
//! into calls of this module, handing the component itself along: it is the screen under
//! test, so everything `Screen<T>` gives a Rust test is done on it directly. rdilc's
//! registration glue makes one instance for the whole suite ([`begin`]), then runs
//! initTestCase() / init() / each test_* / cleanup() / cleanupTestCase() through
//! [`call_ctx`], and [`end`] at the end.
//!
//! A TestCase's viewport is always the default 400x800 dp at 2.625: nothing in a .test.dil
//! can pass another.
//!
//! Here: the checks, taps, long presses, swipes, virtual time, typing, a key click, Back,
//! and `SignalSpy { }` (attached by the suite's start, read by count / clear / wait /
//! signalArguments). The mouse actions are not here yet.

use crate::find::{self, Found};
use rdil_core::frame::run_frame_tasks;
use rdil_render::draw::DrawList;
use rdil_ui::input::{InputEvent, InputKind};
use rdil_ui::{Component, Ctx, Cx, Rect};
use std::cell::RefCell;
use std::thread::LocalKey;

/// What a generated TestCase keeps for this module: its clock, its draw list.
pub struct TestCaseState {
    dl: DrawList,
    now: f64,
    width: f32,
    height: f32,
    /// Ctx::scale
    scale: f32,
}

impl Default for TestCaseState {
    fn default() -> TestCaseState {
        TestCaseState { dl: DrawList::new(), now: 0.0, width: 400.0, height: 800.0, scale: 2.625 }
    }
}

/// A generated component built on TestCase.
pub trait TestCase: Component {
    fn tc(&mut self) -> &mut TestCaseState;
}

/// The one instance a suite runs on, with its context.
pub struct Running<T: TestCase> {
    pub cx: Cx,
    pub comp: T,
}

/// Where rdilc's glue keeps a suite's instance.
pub type Slot<T> = LocalKey<RefCell<Option<Running<T>>>>;

fn ctx_of(st: &TestCaseState) -> Ctx {
    Ctx { scale: st.scale, dt: 1.0 / 60.0, bounds: Rect::new(0.0, 0.0, st.width * st.scale, st.height * st.scale), px: 1.0, time: st.now, session: Default::default() }
}

/// One frame on the TestCase's own clock; `body` runs inside it, after build().
fn frame_with<T: TestCase>(t: &mut T, cx: &mut Cx, body: impl FnOnce(&mut T, &mut Cx, &Ctx)) {
    cx.begin_frame_time();
    run_frame_tasks(cx);
    let st = t.tc();
    st.now += 1.0 / 60.0;
    let c = ctx_of(st);
    // (the draw list leaves the state while the component is built into it)
    let mut dl = std::mem::replace(&mut st.dl, DrawList::new());
    cx.set_now(c.time * 1000.0);
    cx.set_scale(c.scale);
    cx.begin_drawn_frame(c.scale, c.bounds, &mut dl);
    t.build(cx, &c, &mut dl);
    body(t, cx, &c);
    cx.end_drawn_frame(c.time, &dl);
    t.tc().dl = dl;
}

/// One frame.
pub fn frame<T: TestCase>(t: &mut T, cx: &mut Cx) {
    frame_with(t, cx, |_, _, _| {});
}

/// Makes the suite's instance, and lays it out once: an item's fields are not valid until
/// then.
pub fn begin<T: TestCase>() -> Running<T> {
    crate::screen::install_default_font(TestCaseState::default().scale);
    rdil_render::font::reset_atlas();
    let mut cx = Cx::manual();
    if crate::layout_check_requested() {
        cx.tree.set_layout_check(true);
    }
    let comp = T::new_root(&mut cx);
    let mut r = Running { cx, comp };
    let scale = r.comp.tc().scale;
    r.cx.set_scale(scale);
    frame(&mut r.comp, &mut r.cx);
    r
}

/// The suite is over.
pub fn end<T: TestCase>(r: Running<T>) {
    drop(r);
}

/// Runs `body` inside one real frame, the instance's own build() already having run
/// first: every test_* / init / cleanup goes through this, never bare, so what a test
/// writes is recomputed as an app would see it.
pub fn call_ctx<T: TestCase>(slot: &'static Slot<T>, body: impl FnOnce(&mut T, &mut Cx, &Ctx)) {
    slot.with(|s| {
        if let Some(r) = s.borrow_mut().as_mut() {
            frame_with(&mut r.comp, &mut r.cx, body);
        }
    });
}

/// `wait(ms)`: frames at a fixed step until the instance's own clock has moved `ms`.
/// Virtual time, not the machine's.
pub fn advance<T: TestCase>(t: &mut T, cx: &mut Cx, ms: i32) {
    let until = t.tc().now + ms as f64 / 1000.0;
    loop {
        frame(t, cx);
        if t.tc().now >= until {
            break;
        }
    }
}

fn push<T: TestCase>(t: &mut T, cx: &mut Cx, kind: InputKind, x: f32, y: f32) {
    let time = t.tc().now;
    cx.tree.push_input(InputEvent { kind, id: 1, x, y, time, ..InputEvent::default() });
}

fn tap_px<T: TestCase>(t: &mut T, cx: &mut Cx, px: f32, py: f32) {
    push(t, cx, InputKind::Press, px, py);
    frame(t, cx);
    push(t, cx, InputKind::Release, px, py);
    frame(t, cx);
    frame(t, cx); // the release's own frame, and the one a handler shows in
}

/// Where `selector`'s element is, in screen px. A selector that matches nothing fails the
/// test, naming it.
#[track_caller]
fn rect_of<T: TestCase>(t: &mut T, cx: &mut Cx, selector: &str) -> Rect {
    let (root, scale) = (t.root(), t.tc().scale);
    let found = Found::new(find::find_one(cx, t.reflect(), root, selector, scale), selector);
    found.rect(&cx.tree)
}

/// `tap("#save")`: a tap in the middle of what the selector finds.
#[track_caller]
pub fn tap_sel<T: TestCase>(t: &mut T, cx: &mut Cx, selector: &str) {
    let r = rect_of(t, cx, selector);
    tap_px(t, cx, r.x + r.w * 0.5, r.y + r.h * 0.5);
}

/// `tap(x, y)`: a point in dp, like anything else in a .dil.
pub fn tap_xy<T: TestCase>(t: &mut T, cx: &mut Cx, x: f32, y: f32) {
    let scale = t.tc().scale;
    tap_px(t, cx, x * scale, y * scale);
}

/// The test actions mouseClick / mousePress / mouseRelease / mouseMove /
/// mouseDoubleClickSequence (DIL's TestCaseBase::dil_test_mouse_).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum MouseOp {
    Click,
    Press,
    Release,
    Move,
    DoubleClick,
}

/// A target's point in screen px: dp `x`/`y` from its top-left, NaN for its middle
/// (DIL's dil_test_point_).
#[track_caller]
fn point_of<T: TestCase>(t: &mut T, cx: &mut Cx, selector: &str, x: f32, y: f32) -> (f32, f32) {
    let r = rect_of(t, cx, selector);
    let scale = t.tc().scale;
    (if x.is_nan() { r.x + r.w * 0.5 } else { r.x + x * scale }, if y.is_nan() { r.y + r.h * 0.5 } else { r.y + y * scale })
}

/// Button numbers (1 left, 2 right, 4 middle) as the runtime's; anything else left.
fn mouse_button(bits: i32) -> u8 {
    match bits {
        2 => rdil_ui::input::RIGHT_BUTTON,
        4 => rdil_ui::input::MIDDLE_BUTTON,
        _ => rdil_ui::input::LEFT_BUTTON,
    }
}

fn mouse_push<T: TestCase>(t: &mut T, cx: &mut Cx, kind: InputKind, (x, y): (f32, f32), button: u8, modifiers: i32) {
    let time = t.tc().now;
    cx.tree.push_input(InputEvent { kind, device: rdil_ui::input::PointerDevice::Mouse, button, id: 0, x, y, modifiers, time, ..InputEvent::default() });
}

/// `mouseClick(target[, x, y, button, modifiers, delay])` and the rest of [`MouseOp`]: a
/// mouse at the target's point, each step with its frame, after `delay` ms. (DIL also
/// presses the modifier keys around it; here they ride on the events.)
#[track_caller]
#[allow(clippy::too_many_arguments)]
pub fn mouse<T: TestCase>(t: &mut T, cx: &mut Cx, op: MouseOp, selector: &str, x: f32, y: f32, button: i32, modifiers: i32, delay: i32) {
    if delay > 0 {
        advance(t, cx, delay);
    }
    let p = point_of(t, cx, selector, x, y);
    let b = mouse_button(button);
    match op {
        MouseOp::Press => {
            mouse_push(t, cx, InputKind::Hover, p, 0, modifiers);
            mouse_push(t, cx, InputKind::Press, p, b, modifiers);
            frame(t, cx);
        }
        MouseOp::Release => {
            mouse_push(t, cx, InputKind::Release, p, b, modifiers);
            frame(t, cx);
        }
        MouseOp::Move => {
            // a button held (`buttons`, as a move takes it) drags; none hovers
            let kind = if button != 0 { InputKind::Move } else { InputKind::Hover };
            mouse_push(t, cx, kind, p, 0, modifiers);
            frame(t, cx);
        }
        MouseOp::Click | MouseOp::DoubleClick => {
            for _ in 0..if op == MouseOp::DoubleClick { 2 } else { 1 } {
                mouse_push(t, cx, InputKind::Hover, p, 0, modifiers);
                mouse_push(t, cx, InputKind::Press, p, b, modifiers);
                frame(t, cx);
                mouse_push(t, cx, InputKind::Release, p, b, modifiers);
                frame(t, cx);
            }
            frame(t, cx);
        }
    }
}

/// `mouseDrag(target, x, y, dx, dy[, button, modifiers, delay])`: pressed at the point,
/// moved halfway first (past the drag threshold), then to the end, and released.
#[track_caller]
#[allow(clippy::too_many_arguments)]
pub fn mouse_drag<T: TestCase>(t: &mut T, cx: &mut Cx, selector: &str, x: f32, y: f32, dx: f32, dy: f32, button: i32, modifiers: i32, delay: i32) {
    if delay > 0 {
        advance(t, cx, delay);
    }
    let (px, py) = point_of(t, cx, selector, x, y);
    let scale = t.tc().scale;
    let (pdx, pdy) = (dx * scale, dy * scale);
    let b = mouse_button(button);
    mouse_push(t, cx, InputKind::Hover, (px, py), 0, modifiers);
    mouse_push(t, cx, InputKind::Press, (px, py), b, modifiers);
    frame(t, cx);
    mouse_push(t, cx, InputKind::Move, (px + pdx * 0.5, py + pdy * 0.5), b, modifiers);
    frame(t, cx);
    mouse_push(t, cx, InputKind::Move, (px + pdx, py + pdy), b, modifiers);
    frame(t, cx);
    mouse_push(t, cx, InputKind::Release, (px + pdx, py + pdy), b, modifiers);
    frame(t, cx);
    frame(t, cx);
}

/// `mouseWheel(target, x, y, xDelta, yDelta[, buttons, modifiers, delay])`: deltas
/// are eighths of a degree, 120 a notch; the runtime's wheel takes notches.
#[track_caller]
#[allow(clippy::too_many_arguments)]
pub fn mouse_wheel<T: TestCase>(t: &mut T, cx: &mut Cx, selector: &str, x: f32, y: f32, xd: f32, yd: f32, modifiers: i32, delay: i32) {
    if delay > 0 {
        advance(t, cx, delay);
    }
    let (px, py) = point_of(t, cx, selector, x, y);
    let time = t.tc().now;
    cx.tree.push_input(InputEvent { kind: InputKind::Wheel, device: rdil_ui::input::PointerDevice::Mouse, x: px, y: py, wheel_x: xd / 120.0, wheel_y: yd / 120.0, modifiers, time, ..InputEvent::default() });
    frame(t, cx);
}

#[track_caller]
pub fn long_press<T: TestCase>(t: &mut T, cx: &mut Cx, selector: &str, ms: i32) {
    let r = rect_of(t, cx, selector);
    let (px, py) = (r.x + r.w * 0.5, r.y + r.h * 0.5);
    push(t, cx, InputKind::Press, px, py);
    advance(t, cx, ms);
    push(t, cx, InputKind::Release, px, py);
    frame(t, cx);
    frame(t, cx);
}

#[track_caller]
pub fn double_tap<T: TestCase>(t: &mut T, cx: &mut Cx, selector: &str) {
    tap_sel(t, cx, selector);
    tap_sel(t, cx, selector);
}

/// `swipe("#list", dx, dy[, ms])`: a finger dragged from the middle of the element by
/// (dx, dy) dp.
#[track_caller]
pub fn swipe<T: TestCase>(t: &mut T, cx: &mut Cx, selector: &str, dx: f32, dy: f32, ms: i32) {
    let r = rect_of(t, cx, selector);
    let (px, py) = (r.x + r.w * 0.5, r.y + r.h * 0.5);
    let scale = t.tc().scale;
    let (pdx, pdy) = (dx * scale, dy * scale);
    let steps = (ms / 16).max(1);
    push(t, cx, InputKind::Press, px, py);
    frame(t, cx);
    for i in 1..=steps {
        let k = i as f32 / steps as f32;
        push(t, cx, InputKind::Move, px + pdx * k, py + pdy * k);
        frame(t, cx);
    }
    push(t, cx, InputKind::Release, px + pdx, py + pdy);
    frame(t, cx);
    frame(t, cx);
}

/// tryVerify / tryCompare: the instance's frames run until `done` holds or `ms` of the
/// machine's time have passed. Says whether it held.
pub fn wait_until<T: TestCase>(t: &mut T, cx: &mut Cx, mut done: impl FnMut(&mut T, &mut Cx) -> bool, ms: i32) -> bool {
    let until = std::time::Instant::now() + std::time::Duration::from_millis(ms.max(0) as u64);
    loop {
        if done(t, cx) {
            return true;
        }
        if std::time::Instant::now() >= until {
            return false;
        }
        frame(t, cx);
    }
}

// ---- keys ----------------------------------------------------------------------------

/// `keyClick(key[, modifiers])`: a key pressed and let go, then the frame that routes both.
pub fn key_click<T: TestCase>(t: &mut T, cx: &mut Cx, code: i32, modifiers: i32) {
    cx.tree.key(true, code, modifiers, "", false);
    cx.tree.key(false, code, modifiers, "", false);
    frame(t, cx);
}

/// `keyPress(key[, modifiers, delay])`: a key put down, and its frame.
pub fn key_press<T: TestCase>(t: &mut T, cx: &mut Cx, code: i32, modifiers: i32, delay: i32) {
    if delay > 0 {
        advance(t, cx, delay);
    }
    cx.tree.key(true, code, modifiers, "", false);
    frame(t, cx);
}

/// ...and let go.
pub fn key_release<T: TestCase>(t: &mut T, cx: &mut Cx, code: i32, modifiers: i32, delay: i32) {
    if delay > 0 {
        advance(t, cx, delay);
    }
    cx.tree.key(false, code, modifiers, "", false);
    frame(t, cx);
}

/// `keySequence("Ctrl+K, Ctrl+C")`, as rdilc read it ("key:modifiers,key:modifiers"): each step
/// a press and a release with its modifiers held, and a frame. (DIL also presses the modifier
/// keys around it; here they ride on the events, as the mouse's do.)
pub fn key_sequence<T: TestCase>(t: &mut T, cx: &mut Cx, encoded: &str) {
    for step in encoded.split(',').filter(|s| !s.is_empty()) {
        let (key, mods) = step.split_once(':').unwrap_or((step, "0"));
        key_click(t, cx, key.parse().unwrap_or(0), mods.parse().unwrap_or(0));
    }
}

/// `ignoreWarning(text)`: exactly that warning is expected from what follows.
pub fn ignore_warning(text: &str, at: Loc) {
    crate::runner::expect_log(crate::Level::Warning, text, false, at);
}

/// `touchEvent(target).press(0, target, x, y).commit()`: the steps wait in the sequence and
/// commit() sends them in one frame, as TouchEventSequence (DIL's TouchSeq). Where a step
/// is, is worked out when it is written.
#[derive(Debug, Default)]
pub struct TouchSeq {
    steps: Vec<(InputKind, i32, (f32, f32))>,
}

impl TouchSeq {
    #[track_caller]
    #[allow(clippy::too_many_arguments)]
    fn step<T: TestCase>(mut self, t: &mut T, cx: &mut Cx, kind: InputKind, id: i32, selector: &str, x: f32, y: f32) -> TouchSeq {
        self.steps.push((kind, id, point_of(t, cx, selector, x, y)));
        self
    }

    #[track_caller]
    pub fn press<T: TestCase>(self, t: &mut T, cx: &mut Cx, id: i32, selector: &str, x: f32, y: f32) -> TouchSeq {
        self.step(t, cx, InputKind::Press, id, selector, x, y)
    }

    #[track_caller]
    pub fn move_to<T: TestCase>(self, t: &mut T, cx: &mut Cx, id: i32, selector: &str, x: f32, y: f32) -> TouchSeq {
        self.step(t, cx, InputKind::Move, id, selector, x, y)
    }

    #[track_caller]
    pub fn release<T: TestCase>(self, t: &mut T, cx: &mut Cx, id: i32, selector: &str, x: f32, y: f32) -> TouchSeq {
        self.step(t, cx, InputKind::Release, id, selector, x, y)
    }

    pub fn commit<T: TestCase>(mut self, t: &mut T, cx: &mut Cx) -> TouchSeq {
        let time = t.tc().now;
        for (kind, id, (x, y)) in self.steps.drain(..) {
            // touch ids from 1: 0 is the mouse's
            cx.tree.push_input(InputEvent { kind, id: id + 1, x, y, time, ..InputEvent::default() });
        }
        frame(t, cx);
        self
    }
}

/// `type("9.99")`: one key event per character, its text carried on it (what an IME
/// session hands the runtime), each with its frame.
pub fn type_text<T: TestCase>(t: &mut T, cx: &mut Cx, text: &str) {
    for ch in text.chars() {
        let mut b = [0u8; 4];
        let s = ch.encode_utf8(&mut b);
        cx.tree.key(true, 0, 0, s, false);
        cx.tree.key(false, 0, 0, s, false);
        frame(t, cx);
    }
}

/// `back()`: the whole back chain, as on a phone. Whether something took it.
pub fn back<T: TestCase>(t: &mut T, cx: &mut Cx) -> bool {
    let key = rdil_ui::keys::Key_Back;
    cx.tree.key(true, key, 0, "", false);
    cx.tree.key(false, key, 0, "", false);
    frame(t, cx);
    let took = cx.tree.key_results().iter().any(|r| r.key == key && r.press && r.accepted);
    for _ in 0..3 {
        frame(t, cx);
    }
    took
}

// ---- SignalSpy { } -------------------------------------------------------------------

/// A TestCase's `SignalSpy { target: x; signalName: "s" }`, attached as its suite starts:
/// `target` is the id path from the TestCase ("" for the TestCase itself).
pub fn spy_attach<T: TestCase>(t: &mut T, cx: &mut Cx, target: &str, signal: &str) -> crate::screen::SignalSpy {
    let mut spy = crate::screen::SignalSpy::named(signal);
    let sink = spy.sink();
    let attached = if target.is_empty() {
        t.reflect_mut().is_some_and(|top| {
            let has = top.type_info().find_callback(signal).is_some();
            if has {
                top.attach(sink);
            }
            has
        })
    } else {
        let comp = t.reflect().and_then(|top| find::find_component(cx, top, target));
        comp.and_then(|c| {
            c.with(cx, |k, _| {
                let has = k.type_info().find_callback(signal).is_some();
                if has {
                    k.attach(sink);
                }
                has
            })
        })
        .unwrap_or(false)
    };
    if attached {
        spy.set_valid();
    }
    spy
}

/// `spy.wait(ms)`: the instance's frames, on its own clock (virtual time), until the spy
/// hears one more emission or `ms` have passed. Whether it did.
pub fn spy_wait<T: TestCase>(t: &mut T, cx: &mut Cx, spy: &crate::screen::SignalSpy, ms: i32) -> bool {
    let before = spy.count();
    let until = t.tc().now + ms.max(0) as f64 / 1000.0;
    while spy.count() == before && t.tc().now < until {
        frame(t, cx);
    }
    spy.count() > before
}

/// What `spy.signalArguments[i][j]` reads as, in the .dil's type of that argument.
pub trait FromSpyValue: Default {
    fn from_spy(v: &rdil_ui::reflect::Value) -> Self;
}

impl FromSpyValue for i32 {
    fn from_spy(v: &rdil_ui::reflect::Value) -> i32 {
        v.as_int()
    }
}

impl FromSpyValue for f64 {
    fn from_spy(v: &rdil_ui::reflect::Value) -> f64 {
        v.as_real()
    }
}

impl FromSpyValue for bool {
    fn from_spy(v: &rdil_ui::reflect::Value) -> bool {
        v.as_bool()
    }
}

impl FromSpyValue for String {
    fn from_spy(v: &rdil_ui::reflect::Value) -> String {
        v.as_string().to_string()
    }
}

/// Argument `j` of emission `i` (its type's default when there was none).
pub fn spy_arg<V: FromSpyValue>(spy: &crate::screen::SignalSpy, i: i32, j: usize) -> V {
    usize::try_from(i).ok().and_then(|i| spy.value(i, j)).map_or_else(V::default, |v| V::from_spy(&v))
}

// ---- the checks, as rdilc writes them: the expression's text and its .dil line ----

pub use crate::runner::{Loc, fail, skip, verify};

/// `compare(a, b)`.
pub fn compare<A: PartialEq<B> + std::fmt::Debug, B: std::fmt::Debug>(a: &A, b: &B, ta: &str, tb: &str, at: Loc) -> bool {
    let ok = a == b;
    if ok && crate::runner::quiet_pass() {
        return true;
    }
    crate::runner::compared(ok, ta, tb, &format!("{a:?}"), &format!("{b:?}"), at)
}

/// `fuzzyCompare(a, b, delta)`.
pub fn compare_near(a: f64, b: f64, eps: f64, ta: &str, tb: &str, at: Loc) -> bool {
    let ok = (a - b).abs() <= eps;
    if ok && crate::runner::quiet_pass() {
        return true;
    }
    crate::runner::compared_near(ok, ta, tb, &format!("{a:?}"), &format!("{b:?}"), eps, at)
}
