//! A generated screen, driven headless (dil_test_screen.h): frames on a clock the test
//! moves, a finger or a mouse, selectors, signal spies.
//!
//! ```ignore
//! let mut s: Screen<ui::Counter> = Screen::new();
//! s.tap("#plus");
//! compare!(s.find("#label").text(&mut s), "1");
//! ```
//!
//! Nothing here needs a window or a GPU. `grab()` (the `grab` feature) draws the last
//! frame's draw list through OpenGL, as DIL's goldens are drawn.
//!
//! Here so far: pointer input. Keys, the wheel, hovering and Back come with their routing
//!.

use crate::find::{self, Found};
use crate::runner::{Loc, fail};
use crate::show::quote;
use rdil_core::frame::run_frame_tasks;
use rdil_render::draw::DrawList;
use rdil_ui::input::{InputEvent, InputKind, PointerDevice};
use rdil_ui::reflect::{CompRef, SignalSink, Value};
use rdil_ui::{Component, Ctx, Cx, ItemId, Rect};
use std::cell::RefCell;
use std::rc::Rc;

#[derive(Clone, Copy, Debug)]
pub struct ScreenOptions {
    /// dp
    pub width: f32,
    /// dp
    pub height: f32,
    /// Ctx::scale: density / 160
    pub scale: f32,
    /// seconds per frame() while advancing
    pub dt: f32,
    pub start: f64,
}

impl Default for ScreenOptions {
    fn default() -> ScreenOptions {
        ScreenOptions { width: 400.0, height: 800.0, scale: 2.625, dt: 1.0 / 60.0, start: 0.0 }
    }
}

#[track_caller]
fn here() -> Loc {
    let l = std::panic::Location::caller();
    Loc { file: l.file(), line: l.line() }
}

// ---- the default face (dil_test_screen.cpp's install_default_font) ----

/// The repository's Roboto Flex, in the program rather than read from a path, so a test
/// measures and draws the same text on every machine, a phone's included.
const BUNDLED: [(&str, i32, &[u8]); 3] = [
    ("dil-test/RobotoFlex-Regular", 400, include_bytes!("../fonts/roboto-flex/RobotoFlex-Regular.ttf")),
    ("dil-test/RobotoFlex-Medium", 500, include_bytes!("../fonts/roboto-flex/RobotoFlex-Medium.ttf")),
    ("dil-test/RobotoFlex-Bold", 700, include_bytes!("../fonts/roboto-flex/RobotoFlex-Bold.ttf")),
];

thread_local! {
    static USE_FONT: std::cell::Cell<bool> = const { std::cell::Cell::new(true) };
    /// ours, once installed
    static REGULAR: std::cell::Cell<Option<rdil_render::font::FaceId>> = const { std::cell::Cell::new(None) };
}

/// Off: a screen draws with whatever face is the default (none: no text). On by default.
pub fn use_default_font(on: bool) {
    USE_FONT.with(|u| u.set(on));
}

/// Roboto Flex as sans-serif and the default face at `scale` (16 dp), unless the suite
/// installed a face of its own before its first screen, or replaced ours since. Public for
/// a suite that wants DIL's test timing: DIL's globals (a style's Theme) are made at static
/// initialization, before its Screen installs this face, so a Theme that measures with the
/// face (`textSize`, style_em_px) measures without it there. Such a suite turns
/// [`use_default_font`] off, makes its Screen (whose first frame makes the Theme), then
/// installs the face with this and turns it back on (tests/controls review_1011_test, D85).
pub fn install_default_font(scale: f32) {
    use rdil_render::font;
    if !USE_FONT.with(std::cell::Cell::get) {
        return;
    }
    let regular = match REGULAR.with(std::cell::Cell::get) {
        None => {
            // a face the suite installed itself, before its first screen, stays
            if font::default_face() != font::FaceId::default() {
                return;
            }
            let mut regular = None;
            for (name, weight, data) in BUNDLED {
                let f = font::load_named_static(name, data);
                if f == font::FaceId::default() {
                    continue;
                }
                font::register_face("sans-serif", weight, false, f);
                if weight == 400 {
                    regular = Some(f);
                }
            }
            let Some(r) = regular else { return };
            font::set_default_family("sans-serif");
            REGULAR.with(|c| c.set(Some(r)));
            r
        }
        // replaced by the suite since: its choice
        Some(r) if font::default_face() != r => return,
        Some(r) => r,
    };
    // at this screen's own density, as a host sets 16 dp at its own
    font::set_default(regular, 16.0 * scale);
}

/// Records every emission of one signal of a component (dil_test_signal_spy.h).
#[derive(Clone, Default)]
pub struct SignalSpy {
    name: String,
    rows: Rc<RefCell<Vec<Vec<Value>>>>,
    valid: bool,
}

impl SignalSpy {
    /// A spy for `signal`, not yet attached (a TestCase's, attached by its suite's start).
    pub(crate) fn named(signal: &str) -> SignalSpy {
        SignalSpy { name: signal.to_string(), ..SignalSpy::default() }
    }

    pub(crate) fn set_valid(&mut self) {
        self.valid = true;
    }

    pub(crate) fn sink(&self) -> SignalSink {
        let (name, rows) = (self.name.clone(), self.rows.clone());
        Rc::new(move |signal: &str, args: &[Value]| {
            if signal == name {
                rows.borrow_mut().push(args.to_vec());
            }
        })
    }

    pub fn valid(&self) -> bool {
        self.valid
    }

    pub fn signal_name(&self) -> &str {
        &self.name
    }

    pub fn count(&self) -> usize {
        self.rows.borrow().len()
    }

    pub fn is_empty(&self) -> bool {
        self.rows.borrow().is_empty()
    }

    pub fn clear(&self) {
        self.rows.borrow_mut().clear();
    }

    /// What emission `i` carried; nothing when there was no such emission.
    pub fn at(&self, i: usize) -> Vec<Value> {
        self.rows.borrow().get(i).cloned().unwrap_or_default()
    }

    pub fn last(&self) -> Vec<Value> {
        self.rows.borrow().last().cloned().unwrap_or_default()
    }

    pub fn take_first(&self) -> Vec<Value> {
        let mut rows = self.rows.borrow_mut();
        if rows.is_empty() { Vec::new() } else { rows.remove(0) }
    }

    /// Argument `j` of emission `i`.
    pub fn value(&self, i: usize, j: usize) -> Option<Value> {
        self.rows.borrow().get(i).and_then(|r| r.get(j).cloned())
    }
}

/// A generated screen with everything it needs to run: its context, its clock, its draw
/// list.
pub struct Screen<T: Component> {
    cx: Cx,
    comp: T,
    dl: DrawList,
    opts: ScreenOptions,
    now: f64,
    /// seconds idle() added since the last frame
    idle: f32,
    last_ctx: Ctx,
}

impl<T: Component> Default for Screen<T> {
    fn default() -> Screen<T> {
        Screen::new()
    }
}

impl<T: Component> std::ops::Deref for Screen<T> {
    type Target = T;
    fn deref(&self) -> &T {
        &self.comp
    }
}

impl<T: Component> std::ops::DerefMut for Screen<T> {
    fn deref_mut(&mut self) -> &mut T {
        &mut self.comp
    }
}

impl<T: Component> Screen<T> {
    #[track_caller]
    pub fn new() -> Screen<T> {
        Screen::with(ScreenOptions::default())
    }

    #[track_caller]
    pub fn with(opts: ScreenOptions) -> Screen<T> {
        Screen::with_setup(opts, |_| {})
    }

    /// ...with `setup` run on the new context before the screen is built: what the
    /// platform says while it is made (DIL's drivers set `os_override` before they
    /// construct the screen, and a Dialog orders its buttons as it is made).
    #[track_caller]
    pub fn with_setup(opts: ScreenOptions, setup: impl FnOnce(&mut Cx)) -> Screen<T> {
        // The offscreen context before the first frame (DIL's ScreenHost does the same): a
        // frame built before it exists records its text against atlas pages with no
        // texture, and the first picture of a process lost its text (found by
        // review_1123b's month title, 2026-12-09: nothing called it).
        #[cfg(feature = "grab-any")]
        crate::grab::prepare_grab_context();
        // the face a screen draws with unless the suite chose its own (DIL's prepare_screen)
        install_default_font(opts.scale);
        // every screen starts from an empty atlas, so what one test rasterised is not
        // what the next one's pictures depend on
        rdil_render::font::reset_atlas();
        let mut cx = Cx::manual();
        setup(&mut cx);
        cx.set_scale(opts.scale);
        if crate::layout_check_requested() {
            cx.tree.set_layout_check(true);
        }
        let comp = T::new_root(&mut cx);
        let mut s = Screen { cx, comp, dl: DrawList::new(), opts, now: opts.start, idle: 0.0, last_ctx: Ctx::default() };
        s.frame(); // an item's fields are not valid until laid out once
        s
    }

    pub fn cx(&mut self) -> &mut Cx {
        &mut self.cx
    }

    pub fn root(&self) -> ItemId {
        self.comp.root()
    }

    /// The screen and its context at once, for a call that needs both.
    pub fn parts(&mut self) -> (&mut T, &mut Cx) {
        (&mut self.comp, &mut self.cx)
    }

    // ---- frames ----

    fn bounds(&self) -> Rect {
        Rect::new(0.0, 0.0, self.opts.width * self.opts.scale, self.opts.height * self.opts.scale)
    }

    /// One frame: build() into the draw list, on the screen's own clock.
    #[track_caller]
    pub fn frame(&mut self) {
        self.cx.begin_frame_time();
        run_frame_tasks(&mut self.cx);
        self.now += self.opts.dt as f64;
        self.cx.set_now(self.now * 1000.0);
        let c = Ctx { scale: self.opts.scale, dt: self.opts.dt + self.idle, bounds: self.bounds(), px: 1.0, time: self.now, session: Default::default() };
        self.idle = 0.0;
        self.cx.set_scale(self.opts.scale);
        self.cx.begin_drawn_frame(c.scale, c.bounds, &mut self.dl);
        self.comp.build(&mut self.cx, &c, &mut self.dl);
        self.report_layout_check();
        self.last_ctx = c;
        self.cx.end_drawn_frame(self.now, &self.dl);
    }

    #[track_caller]
    pub fn frames(&mut self, n: usize) {
        for _ in 0..n {
            self.frame();
        }
    }

    /// Frames for `ms` as a host draws its screen (DIL's tests/runtime-fast-frames
    /// fast_dtest.cpp host_for): each tick a fast frame (`fast::fast_frame`) while only
    /// fast animations asked for one, else a full one. How many of each.
    pub fn host_for(&mut self, ms: u32) -> (u32, u32) {
        self.frame();
        let (mut fast, mut full) = (0, 0);
        let end = self.now + f64::from(ms) / 1000.0;
        while self.now < end {
            let now = self.now + f64::from(self.opts.dt);
            self.cx.set_now(now * 1000.0);
            // a deadline a full frame asked for at a time (a Timer's) comes due: a full frame
            if self.cx.fast_only() && !self.cx.frame_due_in().is_some_and(|ms| ms <= 0.5) {
                let c = Ctx { scale: self.opts.scale, dt: self.opts.dt, bounds: self.bounds(), px: 1.0, time: now, session: Default::default() };
                if self.comp.fast_frame(&mut self.cx, &c, &mut self.dl) {
                    self.now = now;
                    self.cx.take_tree_wants(now);
                    fast += 1;
                    continue;
                }
                // refused: a full frame for this tick instead
                self.cx.set_now(self.now * 1000.0);
            }
            self.frame();
            full += 1;
        }
        (fast, full)
    }

    /// One fast frame (`fast::fast_frame`), as a host draws one when only fast animations
    /// asked for it: true when it was drawn; false when it refused, and nothing changed (a
    /// host then builds a full frame). DIL's tests/runtime-fast-frames fast().
    pub fn fast_frame(&mut self) -> bool {
        let now = self.now + f64::from(self.opts.dt);
        self.cx.set_now(now * 1000.0);
        self.cx.begin_frame_time();
        let c = Ctx { scale: self.opts.scale, dt: self.opts.dt, bounds: self.bounds(), px: 1.0, time: now, session: Default::default() };
        if self.comp.fast_frame(&mut self.cx, &c, &mut self.dl) {
            self.now = now;
            self.cx.take_tree_wants(now);
            return true;
        }
        self.cx.set_now(self.now * 1000.0);
        false
    }

    /// One full frame whose dt is `dt` seconds: 0 draws where everything is now and moves
    /// nothing (DIL's full(s, 0.0f)).
    pub fn frame_dt(&mut self, dt: f32) {
        let keep = self.opts.dt;
        self.opts.dt = dt;
        self.frame();
        self.opts.dt = keep;
    }

    /// The clock jumps `ms` ahead and the next frame's dt stays one frame's: what reads the
    /// frame clock sees the time gone by, what adds up dt sees one step (DIL's tests that
    /// tick with `c.time = 1.0e6; c.dt = 1 / 60`).
    pub fn jump(&mut self, ms: u32) {
        self.now += f64::from(ms) / 1000.0;
    }

    /// Time passes with no frame drawn: the next frame's dt carries it.
    pub fn idle(&mut self, ms: u32) {
        self.now += ms as f64 / 1000.0;
        self.idle += ms as f32 / 1000.0;
    }

    pub fn set_scale(&mut self, scale: f32) {
        self.opts.scale = scale;
    }

    /// The window is resized (or a phone turned) while the screen is up: the region and
    /// Screen.width/height (`rdil_ui::screen::set_size`, as a platform host's resize does)
    /// from the next frame on. (Until 2026-12-09 only the region: Screen.width stayed.)
    pub fn set_size(&mut self, width_dp: f32, height_dp: f32) {
        self.set_region(width_dp, height_dp);
        rdil_ui::screen::set_size(&mut self.cx, width_dp, height_dp);
    }

    /// The region the screen is laid out in, alone (DIL's ScreenHost::set_size): a host
    /// that lays out in less than the display -- the display less a keyboard that came up
    /// -- while Screen.width/height stay the display's.
    pub fn set_region(&mut self, width_dp: f32, height_dp: f32) {
        (self.opts.width, self.opts.height) = (width_dp, height_dp);
    }

    pub fn options(&self) -> &ScreenOptions {
        &self.opts
    }

    /// Seconds, on the screen's clock.
    pub fn now(&self) -> f64 {
        self.now
    }

    /// The draw list of the last frame.
    pub fn draw_list(&self) -> &DrawList {
        &self.dl
    }

    /// Frames until `ms` have passed (at least one).
    #[track_caller]
    pub fn advance(&mut self, ms: u32) {
        let until = self.now + ms as f64 / 1000.0;
        loop {
            self.frame();
            if self.now >= until {
                break;
            }
        }
    }

    /// Whether the screen is at rest: no frame asked for, or none within the minute
    /// (DIL's Screen::at_rest, 2026-12-11: once anything reads the local day, every build
    /// asks to be looked at again at the next midnight and never more than an hour away,
    /// and a settle() that waited for "nothing asked" ran to its cap. rdil has no day
    /// counter yet; the rule is here for when it does).
    pub fn at_rest(&self) -> bool {
        self.cx.frame_wanted_in().is_none_or(|ms| ms > 60_000.0)
    }

    /// Frames until nothing asks for another. Fails -- and says so -- after `cap` of them.
    #[track_caller]
    pub fn settle(&mut self, cap: usize) -> bool {
        self.frame();
        for _ in 1..cap {
            if self.at_rest() {
                return true;
            }
            self.frame();
        }
        fail(&format!("settle(): still wanting a frame after {cap} of them"), here());
        false
    }

    /// Runs `f` on the screen inside a frame of its own -- a function of it, a setter --
    /// then five frames for what it changed to show.
    #[track_caller]
    pub fn call_with(&mut self, f: impl FnOnce(&mut T, &mut Cx, &Ctx)) {
        self.frame();
        let c = self.last_ctx;
        f(&mut self.comp, &mut self.cx, &c);
        self.frames(5);
    }

    /// Runs `f` on the screen between frames, with the last frame's context and no frame
    /// of its own (DIL's drivers' `s->set_x(v)` between `s.frames(n)`): what it changed
    /// shows in the next frame the suite runs.
    pub fn between(&mut self, f: impl FnOnce(&mut T, &mut Cx, &Ctx)) {
        let c = self.last_ctx;
        f(&mut self.comp, &mut self.cx, &c);
    }

    #[track_caller]
    fn report_layout_check(&mut self) {
        let apart = |a: &Rect, b: &Rect| {
            let off = |p: f32, q: f32| p - q > 0.01 || q - p > 0.01;
            off(a.x, b.x) || off(a.y, b.y) || off(a.w, b.w) || off(a.h, b.h)
        };
        let m = self.cx.tree.layout_mismatches();
        let n = m.len();
        let first = m.iter().find(|x| apart(&x.incremental, &x.full)).map(|x| (x.incremental, x.full));
        if n > 0 {
            self.cx.tree.clear_layout_mismatches();
        }
        if let Some((i, f)) = first {
            fail(&format!("incremental layout placed an item at {:.1},{:.1} {:.1}x{:.1}; the whole tree puts it at {:.1},{:.1} {:.1}x{:.1} ({n} item(s) differ)", i.x, i.y, i.w, i.h, f.x, f.y, f.w, f.h), here());
        }
    }

    // ---- finding ----

    /// The first element `selector` matches (see [`crate::find`]'s grammar).
    #[track_caller]
    pub fn find(&mut self, selector: &str) -> Found {
        let (root, scale) = (self.comp.root(), self.opts.scale);
        let top = self.comp.reflect();
        Found::new(find::find_one(&mut self.cx, top, root, selector, scale), selector)
    }

    #[track_caller]
    pub fn find_all(&mut self, selector: &str) -> Vec<Found> {
        let (root, scale) = (self.comp.root(), self.opts.scale);
        let top = self.comp.reflect();
        find::find_all(&mut self.cx, top, root, selector, scale).into_iter().map(|it| Found::new(Some(it), selector)).collect()
    }

    /// Where `selector`'s element is, in screen px.
    #[track_caller]
    pub fn rect(&mut self, selector: &str) -> Rect {
        let f = self.find(selector);
        f.rect(&self.cx.tree)
    }

    /// The text of `selector`'s element.
    #[track_caller]
    pub fn text(&mut self, selector: &str) -> String {
        let f = self.find(selector);
        let top = self.comp.reflect();
        f.text(&mut self.cx, top)
    }

    /// A property of `selector`'s element, as text. An element's lengths are in dp.
    #[track_caller]
    pub fn prop(&mut self, selector: &str, name: &str) -> String {
        let f = self.find(selector);
        let Some(it) = f.item() else {
            fail(&format!("no element matches {}", quote(selector)), here());
            return String::new();
        };
        let scale = self.opts.scale;
        let top = self.comp.reflect();
        find::read_prop(&mut self.cx, top, it, name, scale).unwrap_or_default()
    }

    /// Writes a declared property of `selector`'s component -- the screen's own, or an
    /// instance's -- through its generated setter, inside a frame of its own, then the five
    /// frames call_with() runs (DIL's drivers: `s.bar().set_value(0.75f)`). A failure when
    /// nothing matches or the component has no such settable property of that type.
    #[track_caller]
    pub fn set_prop(&mut self, selector: &str, name: &str, v: Value) {
        let Some(it) = self.find(selector).item() else {
            fail(&format!("no element matches {}", quote(selector)), here());
            return;
        };
        self.frame();
        let c = self.last_ctx;
        let ok = if self.comp.root() == it {
            self.comp.reflect_mut().is_some_and(|k| k.set_prop(&mut self.cx, &c, name, &v))
        } else {
            match self.cx.tree.component_of(it) {
                Some(comp) => comp.with(&mut self.cx, |k, cx| k.set_prop(cx, &c, name, &v)).unwrap_or(false),
                None => false,
            }
        };
        if !ok {
            fail(&format!("{} has no settable property {name} taking {v:?}", quote(selector)), here());
            return;
        }
        self.frames(5);
    }

    // ---- signals ----

    /// Records the screen's own signal `signal` from now on.
    #[track_caller]
    pub fn spy(&mut self, signal: &str) -> SignalSpy {
        let mut spy = SignalSpy { name: signal.to_string(), ..SignalSpy::default() };
        if let Some(top) = self.comp.reflect_mut()
            && top.type_info().find_callback(signal).is_some()
        {
            top.attach(spy.sink());
            spy.valid = true;
        } else {
            fail(&format!("no signal {}", quote(signal)), here());
        }
        spy
    }

    /// ...and that of the instance `target` names (`#card`, `card/inner`).
    #[track_caller]
    pub fn spy_on(&mut self, target: &str, signal: &str) -> SignalSpy {
        let path = target.strip_prefix('#').unwrap_or(target);
        let mut spy = SignalSpy { name: signal.to_string(), ..SignalSpy::default() };
        let comp: Option<CompRef> = match self.comp.reflect() {
            Some(top) => find::find_component(&mut self.cx, top, path),
            None => None,
        };
        let sink = spy.sink();
        let attached = comp.and_then(|c| {
            c.with(&mut self.cx, |k, _| {
                let has = k.type_info().find_callback(signal).is_some();
                if has {
                    k.attach(sink);
                }
                has
            })
        });
        if attached == Some(true) {
            spy.valid = true;
        } else {
            fail(&format!("no signal {} on {}", quote(signal), quote(target)), here());
        }
        spy
    }

    /// Frames until the spy hears one more emission, or `ms` pass. Says whether it did.
    #[track_caller]
    pub fn wait(&mut self, spy: &SignalSpy, ms: u32) -> bool {
        let before = spy.count();
        let until = self.now + ms as f64 / 1000.0;
        while spy.count() == before && self.now < until {
            self.frame();
        }
        spy.count() > before
    }

    // ---- a finger, a mouse ----

    fn dp(&self, v: f32) -> f32 {
        v * self.opts.scale
    }

    fn push(&mut self, kind: InputKind, id: i32, x: f32, y: f32, device: PointerDevice) {
        self.cx.tree.push_input(InputEvent { kind, device, id, x, y, time: self.now, ..InputEvent::default() });
    }

    /// A press at a point in dp, and the frame that routes it.
    #[track_caller]
    pub fn press(&mut self, id: i32, x: f32, y: f32) {
        self.push(InputKind::Press, id, self.dp(x), self.dp(y), PointerDevice::Touch);
        self.frame();
    }

    #[track_caller]
    pub fn pointer_move(&mut self, id: i32, x: f32, y: f32) {
        self.push(InputKind::Move, id, self.dp(x), self.dp(y), PointerDevice::Touch);
        self.frame();
    }

    #[track_caller]
    pub fn release(&mut self, id: i32, x: f32, y: f32) {
        self.push(InputKind::Release, id, self.dp(x), self.dp(y), PointerDevice::Touch);
        self.frame();
    }

    #[track_caller]
    pub fn cancel_input(&mut self) {
        let time = self.now;
        self.cx.tree.cancel_input(time);
        self.frame();
    }

    /// A mouse drag from one point to another (dp), in `steps` moves.
    #[track_caller]
    pub fn mouse_drag(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, steps: u32) {
        let m = PointerDevice::Mouse;
        self.push(InputKind::Press, 0, self.dp(x0), self.dp(y0), m);
        self.frame();
        for i in 1..=steps {
            let t = i as f32 / steps as f32;
            self.push(InputKind::Move, 0, self.dp(x0 + (x1 - x0) * t), self.dp(y0 + (y1 - y0) * t), m);
            self.frame();
        }
        self.push(InputKind::Release, 0, self.dp(x1), self.dp(y1), m);
        self.frame();
    }

    #[track_caller]
    fn tap_px(&mut self, px: f32, py: f32) {
        self.push(InputKind::Press, 1, px, py, PointerDevice::Touch);
        self.frame();
        self.push(InputKind::Release, 1, px, py, PointerDevice::Touch);
        self.frames(2); // the release's own frame, and the one a handler shows in
    }

    /// A tap at a point in dp.
    #[track_caller]
    pub fn tap_at(&mut self, x: f32, y: f32) {
        self.tap_px(self.dp(x), self.dp(y));
    }

    /// A tap in the middle of what `selector` finds.
    #[track_caller]
    pub fn tap(&mut self, selector: &str) {
        let r = self.rect(selector);
        self.tap_px(r.x + r.w * 0.5, r.y + r.h * 0.5);
    }

    #[track_caller]
    pub fn tap_found(&mut self, target: &Found) {
        let r = target.rect(&self.cx.tree);
        self.tap_px(r.x + r.w * 0.5, r.y + r.h * 0.5);
    }

    /// A press held `ms` (900 is past every default threshold), then lifted.
    #[track_caller]
    pub fn long_press(&mut self, selector: &str, ms: u32) {
        let r = self.rect(selector); // screen px already
        let (px, py) = (r.x + r.w * 0.5, r.y + r.h * 0.5);
        self.push(InputKind::Press, 1, px, py, PointerDevice::Touch);
        self.advance(ms);
        self.push(InputKind::Release, 1, px, py, PointerDevice::Touch);
        self.frames(2);
    }

    #[track_caller]
    pub fn double_tap(&mut self, selector: &str) {
        self.tap(selector);
        self.tap(selector);
    }

    #[track_caller]
    fn swipe_at_px(&mut self, px: f32, py: f32, pdx: f32, pdy: f32, ms: u32) {
        let steps = (ms / 16).max(1);
        self.push(InputKind::Press, 1, px, py, PointerDevice::Touch);
        self.frame();
        for i in 1..=steps {
            let t = i as f32 / steps as f32;
            self.push(InputKind::Move, 1, px + pdx * t, py + pdy * t, PointerDevice::Touch);
            self.frame();
        }
        self.push(InputKind::Release, 1, px + pdx, py + pdy, PointerDevice::Touch);
        self.frames(2);
    }

    /// A finger dragged from the middle of what `selector` finds by (dx, dy) dp, over
    /// `ms` (250 is a quick swipe).
    #[track_caller]
    pub fn swipe(&mut self, selector: &str, dx: f32, dy: f32, ms: u32) {
        let r = self.rect(selector);
        self.swipe_at_px(r.x + r.w * 0.5, r.y + r.h * 0.5, self.dp(dx), self.dp(dy), ms);
    }

    #[track_caller]
    pub fn swipe_at(&mut self, x: f32, y: f32, dx: f32, dy: f32, ms: u32) {
        self.swipe_at_px(self.dp(x), self.dp(y), self.dp(dx), self.dp(dy), ms);
    }

    /// One pointer event at a point in dp, of any kind and device, with NO frame after it
    /// (DIL's `dil::input::press(.., device, button, ..)` called directly): a suite that
    /// drives a mouse, or spaces frames itself.
    pub fn input(&mut self, kind: InputKind, id: i32, x: f32, y: f32, device: PointerDevice, button: u8) {
        let (x, y, time) = (self.dp(x), self.dp(y), self.now);
        self.cx.tree.push_input(InputEvent { kind, device, button, id, x, y, time, ..InputEvent::default() });
    }

    /// The wheel turned over a point in dp (notches), and the frame that routes it.
    #[track_caller]
    pub fn wheel(&mut self, x: f32, y: f32, dx: f32, dy: f32) {
        let now = self.now;
        self.cx.tree.wheel(self.dp(x), self.dp(y), dx, dy, now);
        self.frame();
    }

    /// A mouse resting at a point in dp with no button down: what a desktop's pointer does
    /// between clicks (hovered, containsMouse, a menu bar's hover).
    #[track_caller]
    pub fn hover(&mut self, x: f32, y: f32) {
        let now = self.now;
        self.cx.tree.hover(self.dp(x), self.dp(y), now);
        self.frame();
    }

    // ---- keys (DIL's Screen::key, key_down, key_up, type, back) ----

    /// A key pressed and let go (`rdil_ui::keys` codes), then the frame that routes
    /// both.
    #[track_caller]
    pub fn key(&mut self, code: i32, modifiers: i32, text: &str) {
        self.cx.tree.key(true, code, modifiers, text, false);
        self.cx.tree.key(false, code, modifiers, text, false);
        self.frame();
    }

    /// A key held down, and let go: for a click that Shift or Ctrl changes, or a sequence of
    /// presses with a modifier held through it.
    #[track_caller]
    pub fn key_down(&mut self, code: i32, modifiers: i32, text: &str) {
        self.cx.tree.key(true, code, modifiers, text, false);
        self.frame();
    }

    #[track_caller]
    pub fn key_up(&mut self, code: i32, modifiers: i32, text: &str) {
        self.cx.tree.key(false, code, modifiers, text, false);
        self.frame();
    }

    /// One key event per character, its text carried on it -- the shape an IME session
    /// hands the runtime, not a burst of raw key codes.
    #[track_caller]
    pub fn type_text(&mut self, text: &str) {
        for ch in text.chars() {
            let mut b = [0u8; 4];
            self.key(0, 0, ch.encode_utf8(&mut b));
        }
    }

    /// The whole back chain, as on a phone: a popup, a swiped row, a StackView's page, then
    /// the screen's own onBackPressed. Whether something took it.
    #[track_caller]
    pub fn back(&mut self) -> bool {
        // Both queued before the frame that routes them, as a real Back press and release
        // arrive together.
        let back = rdil_ui::keys::Key_Back;
        self.cx.tree.key(true, back, 0, "", false);
        self.cx.tree.key(false, back, 0, "", false);
        self.frame();
        let took = self.cx.tree.key_results().iter().any(|r| r.key == back && r.press && r.accepted);
        self.frames(3);
        took
    }

    // ---- pictures ----

    /// The last frame, drawn.
    #[cfg(feature = "grab-any")]
    pub fn grab(&self) -> crate::grab::Bitmap {
        let (w, h) = ((self.opts.width * self.opts.scale + 0.5) as i32, (self.opts.height * self.opts.scale + 0.5) as i32);
        crate::grab::grab_draw_list(&self.dl, w, h)
    }

    /// ...and the part of it `selector`'s element covers.
    #[cfg(feature = "grab-any")]
    #[track_caller]
    pub fn grab_of(&mut self, selector: &str) -> crate::grab::Bitmap {
        let r = self.rect(selector);
        self.grab().crop(r.x, r.y, r.w, r.h)
    }
}

impl Found {
    /// The text of what was found, through a screen.
    #[track_caller]
    pub fn text_in<T: Component>(&self, s: &mut Screen<T>) -> String {
        let (comp, cx) = s.parts();
        self.text(cx, comp.reflect())
    }

    #[track_caller]
    pub fn prop_in<T: Component>(&self, s: &mut Screen<T>, name: &str) -> String {
        let Some(it) = self.item() else {
            fail(&format!("no element matches {}", quote(self.selector())), here());
            return String::new();
        };
        let scale = s.options().scale;
        let (comp, cx) = s.parts();
        find::read_prop(cx, comp.reflect(), it, name, scale).unwrap_or_default()
    }

    #[track_caller]
    pub fn rect_in<T: Component>(&self, s: &mut Screen<T>) -> Rect {
        self.rect(&s.cx().tree)
    }
}
