//! `Cx`: the frame thread's context (DECISIONS D13, D26). The one type rdilc's generated
//! code is written against, and what every callback is handed: the item tree, the
//! component store, the timers, the posted work, the frame-task hooks and the frame's
//! facts.
//!
//! A host owns one. The headless host is this with a clock a test moves by hand
//! ([`Cx::manual`]); a windowed host makes one on the machine's clock and turns its loop
//! around it. Nothing here sleeps or wakes anything: asking for a frame is a note taken,
//! which whoever turns the loop reads ([`Cx::frame_wanted_in`]).

use crate::item::Tree;
use rdil_core::entity::{Entities, EntityHost};
use rdil_core::frame::{FrameHost, FrameTasks};
use rdil_core::{PostHost, Posted, TimerHost, Timers};
use std::time::Instant;

/// Where the context's time comes from.
#[derive(Clone, Copy, Debug)]
enum Clock {
    /// the machine's steady clock, counted from when the context was made
    Steady(Instant),
    /// milliseconds a test sets and advances
    Manual(f64),
}

pub struct Cx {
    /// Every item of the app: one arena, a root per window and per overlay (D26).
    pub tree: Tree,
    entities: Entities<Cx>,
    posted: Posted<Cx>,
    timers: Timers<Cx>,
    frame_tasks: FrameTasks<Cx>,
    /// Which build of the screen is on screen (frame_shown.rs).
    pub(crate) frames_shown: crate::frame_shown::FramesShown,
    clock: Clock,
    scale: f32,
    /// frames begun: 0 until a frame clock exists (an animation's delay then counts the
    /// dt it is stepped by, as a Timer does)
    frame_serial: u64,
    /// the soonest time (ms on the context's clock) something asked a frame for; None
    /// when nothing did
    wanted_at: Option<f64>,
    /// The soonest frame asked for at a time (`want_frame_in` with ms > 0) rather than for
    /// the next one: DIL's FrameWants `at` beside `next`. Kept apart so a host drawing fast
    /// frames still sees a Timer's deadline come due (R18, runtime-fast-frames).
    dated_at: Option<f64>,
    /// The platform facts a host pushes and a screen reads (screen.rs).
    pub(crate) facts: crate::screen::Facts,
    /// What `persist property` reads and writes (settings.rs).
    pub(crate) settings: crate::settings::Store,
    /// The popups and the overlay they are shown in (popup.rs).
    pub(crate) popups: crate::popup::Popups,
    pub(crate) toasts: crate::toast::Toasts,
    /// The checkable controls that answer for each other (checkgroup.rs).
    pub(crate) checks: crate::checkgroup::Checks,
    /// Which SwipeDelegate row is swiped open (swipe.rs).
    pub(crate) swipes: crate::swipe::Swipes,
    /// The attached ToolTip's hosts and what the items say (tip.rs).
    pub(crate) tips: crate::tip::Tips,
    /// The navigation containers' registries: tabs, pagers (nav.rs).
    pub(crate) nav: crate::nav::Nav,
    /// The Navigators' back stacks and window tokens (navigator.rs).
    pub(crate) navigators: crate::navigator::Navigators,
    /// A declared MenuBar's controls, and the keyboard on the bar (menubar.rs).
    pub(crate) menubars: crate::menubar::MenuBars,
    /// The platform's pickers (pick.rs) and the file dialogs waiting on them (file_dialog.rs).
    pub(crate) picks: crate::pick::Picks,
    pub(crate) file_dialogs: crate::file_dialog::FileDialogs,
    /// The last few Material You schemes made (dyncolor.rs).
    pub(crate) schemes: std::cell::RefCell<crate::dyncolor::Schemes>,
    /// The Window elements' states, and the app's own window's (window.rs).
    pub(crate) windows: crate::window::Windows,
    /// The app's own window as a tray shows and hides it (app_window.rs).
    pub(crate) app_window: crate::app_window::AppWindow,
    /// The models: rows native code owns, or a ListModel's, named by typed ids (D34).
    pub(crate) models: rdil_core::Arena<crate::model::ModelEntry>,
    /// ...and the table models, rows and columns of cells (tablemodel.rs, D38).
    pub(crate) table_models: rdil_core::Arena<crate::tablemodel::TableModelEntry>,
    /// ...and the tree models (treemodel.rs).
    pub(crate) tree_models: rdil_core::Arena<crate::treemodel::TreeModelEntry>,
    /// The .dil's `global`s, one of each for this context (D31), made the first time one
    /// is asked for. Behind a RefCell so a binding can read one while the tree is being
    /// written: the generated accessors take the value out and let go at once.
    pub(crate) globals: crate::globals::Globals,
    /// Moves whenever a global's settable property changes: what reads globals looks at
    /// their versions again only then (DIL's `globals_epoch`).
    globals_epoch: std::cell::Cell<u32>,
    /// Global signals emitted by native code, for a screen to take (D41).
    global_emits: Vec<Box<dyn std::any::Any>>,
    /// What Rust connected to the .dil's signals (D82).
    pub rust_listeners: crate::signals::RustListeners,
    /// What an opt-in module keeps for the frame thread (rdil-net's handlers, a jar...):
    /// one value per type, made the first time it is asked for (D31, D74).
    modules: Vec<(std::any::TypeId, Box<dyn std::any::Any>)>,
    /// A component's functions a module asked to be called at the top of the next frame
    /// (`queue_call`): what a net answer given as a Fire becomes (D74).
    pub(crate) due_calls: Vec<(crate::input::Fire, crate::call::Call)>,
}

impl std::fmt::Debug for Cx {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Cx").field("scale", &self.scale).field("frame_serial", &self.frame_serial).field("wanted_at", &self.wanted_at).finish_non_exhaustive()
    }
}

impl Default for Cx {
    fn default() -> Cx {
        Cx::new()
    }
}

impl Cx {
    /// On the machine's steady clock.
    pub fn new() -> Cx {
        Cx { tree: Tree::new(), entities: Entities::new(), posted: Posted::new(), timers: Timers::default(), frame_tasks: FrameTasks::default(), frames_shown: Default::default(), clock: rdil_core::sysclock::instant_now().map_or(Clock::Manual(0.0), Clock::Steady), scale: 1.0, frame_serial: 0, wanted_at: None, dated_at: None, facts: Default::default(), settings: Default::default(), popups: Default::default(), toasts: Default::default(), checks: Default::default(), swipes: Default::default(), tips: Default::default(), nav: Default::default(), navigators: Default::default(), menubars: Default::default(), picks: Default::default(), file_dialogs: Default::default(), schemes: Default::default(), windows: Default::default(), app_window: Default::default(), models: rdil_core::Arena::new(), table_models: rdil_core::Arena::new(), tree_models: rdil_core::Arena::new(), globals: Default::default(), globals_epoch: std::cell::Cell::new(0), global_emits: Vec::new(), rust_listeners: Default::default(), modules: Vec::new(), due_calls: Vec::new() }
    }

    /// On a clock that stands at 0 until [`Cx::advance`] or [`Cx::set_now`] moves it: a
    /// screen's own time, the same on every run.
    /// An opt-in module's frame-thread state: the one value of type `T` this context
    /// keeps, made with `T::default()` the first time it is asked for.
    pub fn module<T: Default + 'static>(&mut self) -> &mut T {
        let id = std::any::TypeId::of::<T>();
        let at = match self.modules.iter().position(|m| m.0 == id) {
            Some(i) => i,
            None => {
                self.modules.push((id, Box::new(T::default())));
                self.modules.len() - 1
            }
        };
        self.modules[at].1.downcast_mut::<T>().expect("module slot of its own type")
    }

    /// Calls `f` (a component's function, D59) with `a` at the top of the next frame,
    /// through the frame's dispatcher (nav::frame_tasks). A module's answer that arrived
    /// on the frame thread between frames takes this way to a native body.
    pub fn queue_call(&mut self, f: crate::input::Fire, a: crate::call::Call) {
        self.due_calls.push((f, a));
        self.want_frame_in(0.0);
    }

    /// The module's state, when it was ever made.
    pub fn module_if<T: 'static>(&mut self) -> Option<&mut T> {
        let id = std::any::TypeId::of::<T>();
        self.modules.iter_mut().find(|m| m.0 == id).and_then(|m| m.1.downcast_mut::<T>())
    }

    pub fn manual() -> Cx {
        Cx { clock: Clock::Manual(0.0), ..Cx::new() }
    }

    /// Whether the clock is one a test moves.
    pub fn is_manual(&self) -> bool {
        matches!(self.clock, Clock::Manual(_))
    }

    /// Moves a manual clock on by `ms` (never back). Does nothing on the steady clock.
    pub fn advance(&mut self, ms: f64) {
        if let Clock::Manual(now) = &mut self.clock {
            *now += ms.max(0.0);
        }
    }

    /// Sets a manual clock, which only goes forward. Does nothing on the steady clock.
    pub fn set_now(&mut self, ms: f64) {
        if let Clock::Manual(now) = &mut self.clock {
            *now = now.max(ms);
        }
    }

    /// Device pixels per dp.
    pub fn scale(&self) -> f32 {
        self.scale
    }

    pub fn set_scale(&mut self, scale: f32) {
        if scale > 0.0 {
            self.scale = scale;
        }
    }

    /// How many frames have begun (DIL's `frame_serial`).
    pub fn frame_serial(&self) -> u64 {
        self.frame_serial
    }

    /// A global's signal from native code: heard at the top of the next frame.
    pub fn queue_global_emit(&mut self, e: Box<dyn std::any::Any>) {
        self.global_emits.push(e);
        self.want_frame_in(0.0);
    }

    /// The oldest queued emit of type `E` (a generated file's own).
    pub fn take_global_emit<E: 'static>(&mut self) -> Option<E> {
        let at = self.global_emits.iter().position(|e| e.is::<E>())?;
        self.global_emits.remove(at).downcast::<E>().ok().map(|e| *e)
    }

    pub fn globals_epoch(&self) -> u32 {
        // DIL's sum: the setters' bumps, the platform's versions and the language's
        self.globals_epoch.get().wrapping_add(self.facts.epoch()).wrapping_add(self.tree.keyboard_navigation_version()).wrapping_add(rdil_text::i18n::version())
    }

    /// A global's property changed: what reads globals looks again.
    pub fn bump_globals_epoch(&self) {
        self.globals_epoch.set(self.globals_epoch.get().wrapping_add(1));
    }

    /// Counts a frame and tells the tree which it is. A fast frame is one too (DIL counts in
    /// set_frame_time()): a refused paint cache waits a number of frames to be tried again.
    pub(crate) fn count_frame(&mut self) {
        self.frame_serial += 1;
        self.tree.set_frame_serial(self.frame_serial);
    }

    /// Counts a frame, tells the tree which it is, and forgets what asked for it.
    pub fn begin_frame(&mut self) {
        self.frame_serial += 1;
        self.tree.set_frame_serial(self.frame_serial);
        self.wanted_at = None;
        self.dated_at = None;
    }

    /// What every drawn frame does before anything is built (DIL's begin_common): the
    /// frame is counted, the atlas is ready to hand out glyphs, the app font's dp size has
    /// its scale, and the draw list starts fresh, clipped to `display`.
    pub fn begin_drawn_frame(&mut self, scale: f32, display: crate::Rect, dl: &mut rdil_render::draw::DrawList) {
        self.count_build();
        self.begin_frame();
        rdil_render::font::frame_begin();
        rdil_render::font::set_frame_scale(scale);
        dl.begin(rdil_render::draw::ClipRect { x0: display.x, y0: display.y, x1: display.x + display.w, y1: display.y + display.h });
        crate::nav::stack_fast_refresh(self); // a native fast animation names what it moves now
        if <crate::flick::Flickable as rdil_core::used::Optional>::used().on() && crate::flick::pull::has_look() {
            // the style's pull look as it is now (a dark/light flip shows at once)
            let l = crate::flick::pull::look(self);
            self.tree.set_pull_look(l);
        }
        self.tree.fast_frame_begin(display); // which items fast animations move (fast.rs)
    }

    /// ...and after it is built: the glyphs this frame rasterised go up, one upload per
    /// atlas page that changed, and what the items asked for becomes the context's note.
    ///
    /// `dl` is the list the frame was drawn into: the one a fast frame may draw again
    /// (`fast::fast_frame`, when [`Cx::fast_only`] says the next frame is one).
    pub fn end_drawn_frame(&mut self, frame_time: f64, dl: &rdil_render::draw::DrawList) {
        rdil_render::font::flush_uploads();
        crate::pictures::after_frame(); // dropped pictures' textures, with no Image left to tick
        self.tree.fast_frame_end(dl);
        if self.tree.timers_restless() {
            self.tree.want_next_frame();
        }
        self.tree.canvases.frame_at(frame_time);
        self.take_tree_wants(frame_time);
    }

    /// Whether the frame last asked for was asked for by fast animations alone: the host
    /// may then draw it with `fast::fast_frame`, and builds a full one if that refuses.
    /// After a fast frame the host calls [`Cx::take_tree_wants`], as after a built one.
    pub fn fast_only(&self) -> bool {
        self.tree.fast_only()
    }

    /// Something wants a frame `ms` from now (DIL's `want_frame_in`; 0 is
    /// `want_next_frame`). Nothing is woken: whoever turns the loop reads
    /// [`Cx::frame_wanted_in`].
    pub fn want_frame_in(&mut self, ms: f64) {
        let at = self.now_ms() + ms.max(0.0);
        self.wanted_at = Some(self.wanted_at.map_or(at, |w| w.min(at)));
        if ms > 0.0 {
            self.dated_at = Some(self.dated_at.map_or(at, |w| w.min(at)));
        }
    }

    /// What the items asked for while they ticked and were laid out, taken into the
    /// context's own note. `frame_time` is the frame clock's time, in seconds, that their
    /// `want_frame_at` times are on.
    pub fn take_tree_wants(&mut self, frame_time: f64) {
        let (next, at) = self.tree.take_frame_wants();
        if next {
            self.want_frame_in(0.0);
        }
        if let Some(at) = at {
            self.want_frame_in((at - frame_time) * 1000.0);
        }
    }

    /// What was asked of the next frame, dropped: for a host whose frame was built and not
    /// shown, and is tried again later by a whole build, which asks again. (Left standing,
    /// the request was read again at every turn of the loop -- frame_wanted_in() takes
    /// nothing -- and brought the retry straight back.) The timers are not touched.
    pub fn drop_frame_wants(&mut self) {
        self.wanted_at = None;
    }

    /// Milliseconds until the soonest frame anything asked for -- an explicit request or a
    /// pending timer -- or None when the loop may sleep for good ("idle is free").
    pub fn frame_wanted_in(&self) -> Option<f64> {
        let now = self.now_ms();
        let asked = self.wanted_at.map(|at| (at - now).max(0.0));
        let timer = self.timers.ms_until_next(now);
        match (asked, timer) {
            (Some(a), Some(t)) => Some(a.min(t)),
            (a, t) => a.or(t),
        }
    }

    /// Milliseconds until the soonest frame asked for at a time -- a Timer's tick, an
    /// animation's delay running out, `want_frame_in(ms > 0)` -- leaving out "the next
    /// frame". A host drawing fast frames (only fast animations asked for the next) draws a
    /// full one instead once this is due: fast frames tick nothing, and the deadline the
    /// last full frame asked for lasts through them (DIL's FrameWants `at`).
    pub fn frame_due_in(&self) -> Option<f64> {
        let now = self.now_ms();
        let dated = self.dated_at.map(|at| (at - now).max(0.0));
        let timer = self.timers.ms_until_next(now);
        match (dated, timer) {
            (Some(a), Some(t)) => Some(a.min(t)),
            (a, t) => a.or(t),
        }
    }
}

impl PostHost for Cx {
    fn posted(&mut self) -> &mut Posted<Cx> {
        &mut self.posted
    }
}

impl TimerHost for Cx {
    fn timers(&mut self) -> &mut Timers<Cx> {
        &mut self.timers
    }
    fn timers_ref(&self) -> &Timers<Cx> {
        &self.timers
    }
    fn now_ms(&self) -> f64 {
        match self.clock {
            Clock::Steady(start) => start.elapsed().as_secs_f64() * 1000.0,
            Clock::Manual(now) => now,
        }
    }
}

impl FrameHost for Cx {
    fn frame_tasks(&mut self) -> &mut FrameTasks<Cx> {
        &mut self.frame_tasks
    }
}

impl EntityHost for Cx {
    fn entities(&mut self) -> &mut Entities<Cx> {
        &mut self.entities
    }
    fn entities_ref(&self) -> &Entities<Cx> {
        &self.entities
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rdil_core::timer::{after, run_due_timers};

    #[test]
    fn a_manual_clock_moves_only_when_told() {
        let mut h = Cx::manual();
        assert_eq!(h.now_ms(), 0.0);
        after(&mut h, 30.0, |h: &mut Cx| h.set_scale(2.0));
        assert_eq!(h.frame_wanted_in(), Some(30.0));
        h.advance(10.0);
        assert_eq!(run_due_timers(&mut h), 0);
        assert_eq!(h.frame_wanted_in(), Some(20.0));
        h.set_now(5.0); // never back
        assert_eq!(h.now_ms(), 10.0);
        h.advance(20.0);
        assert_eq!(run_due_timers(&mut h), 1);
        assert_eq!(h.scale(), 2.0);
        assert_eq!(h.frame_wanted_in(), None);
    }

    #[test]
    fn a_wanted_frame_is_a_note() {
        let mut h = Cx::manual();
        assert_eq!(h.frame_wanted_in(), None);
        h.want_frame_in(50.0);
        h.want_frame_in(8.0);
        assert_eq!(h.frame_wanted_in(), Some(8.0));
        h.begin_frame();
        assert_eq!((h.frame_serial(), h.frame_wanted_in()), (1, None));
    }
}
