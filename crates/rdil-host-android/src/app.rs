//! The Android host's loop (DIL's dil_app_android.cpp): the activity's commands and input
//! in, EGL + GLES 3 out, on the thread the glue made for the activity.
//!
//! It draws only when something asks. A frame is due when something marked the screen dirty
//! -- input, a lifecycle or configuration change, a new window, work finished on another
//! thread -- or when the last frame asked for one (`next`, or a time `at`); otherwise the
//! loop sleeps in ALooper_pollOnce() and nothing runs.
//!
//! One loop a thread, its state on the thread's own stack: nothing calls back into it, so
//! unlike the Windows host's it is simply borrowed. Android may start a new activity's
//! thread while the one before it is still tearing down; each has a context, a renderer
//! and a screen of its own, and only the newest touches what is the process's
//! (`activity::is_current`).

use crate::activity::{self, is_current};
use crate::diag::{PerfHint, Props, log_startup};
use crate::surface::{Egl, Opened, Swap};
use crate::{config, fonts, ime, input, loge, logi, permissions};
use rdil_core::trace;
use rdil_core::pacing::{FrameDivisor, FramePacer, FrameSchedule};
use rdil_core::{PostHost, TimerHost};
use rdil_render::draw::{DamageTracker, DrawList, FrameDamage, Vec2, set_draw_shared, solid_color_at};
use rdil_sys::android::glue::{self, App, Cmd, Input, Source};
use rdil_sys::android::ndk::{now_seconds, vsync};
use rdil_ui::hostloop::{FrameLog, PaceTrace, Paced, Why};
use rdil_ui::phase::{self, Phase};
use rdil_ui::registry::AnyComponent;
use rdil_ui::screen::{self, app::State};
use rdil_ui::{Component, Ctx, Cx, Rect};
use std::cell::Cell;
use std::process::ExitCode;
use std::sync::Arc;

thread_local! {
    /// whether the app is in the foreground, for the platform host, which has no Cx in hand
    static ACTIVE: Cell<bool> = const { Cell::new(false) };
    /// which of the displays the activity is on
    static DISPLAY: Cell<usize> = const { Cell::new(0) };
}

pub(crate) fn is_active() -> bool {
    ACTIVE.with(Cell::get)
}

pub(crate) fn set_display_index(cx: &mut Cx, index: usize) {
    if DISPLAY.with(|d| d.replace(index)) != index {
        screen::bump_version(cx);
    }
}

/// The loop's state (DIL's AppLoop).
struct AppLoop {
    id: u64,
    app: App,
    cx: Cx,
    screen: Option<Box<dyn AnyComponent>>,
    per_frame: Option<Box<dyn FnMut(&mut Cx)>>,
    dl: DrawList,
    egl: Egl,

    /// dirty / next / at / hold_until / fast_next, as every host's (rdil-core's
    /// FrameSchedule), on the monotonic clock. A frame that changed nothing on screen is
    /// not swapped, and the swap is what held the loop to the display: an animation nobody
    /// can see then rebuilt the screen back to back, a whole core. So a skipped frame that
    /// wants the next holds it until the next vsync is heard (the schedule's `beat` is the
    /// count of them), or a period has passed.
    sched: FrameSchedule,
    /// the wake was a posted task's (the frame log's `post`)
    posted: bool,
    /// A frame is started when a vsync is heard, one frame a vsync, whatever asked for it.
    /// Started the moment it was asked for instead, frames went to the display faster than
    /// it took them whenever two fell in one period (a touch, then the animation it
    /// started), and from then on every frame was built and then waited most of a period
    /// for a buffer to draw into: on screen a period older than it need be, with the wait
    /// counted as the frame's work (measured 2026-12-22: 15 ms of a 16.7 ms period, after a
    /// 0.6 ms build). The wait is now before the build, in the loop's sleep, where input
    /// still arrives.
    ///
    /// `used_vsync` is the vsync the last frame was started for and `wait_since` when a due
    /// frame began waiting for the next: it is drawn anyway two periods on (a display that
    /// is off sends none), and at once where there is no choreographer -- the swap paces
    /// the loop then, as it did. `debug.dil.vsyncpace 0` turns it off, to compare.
    used_vsync: u32,
    wait_since: f64,
    /// Frames that cannot keep up with the display (rdil-core's FrameDivisor). A frame
    /// starts at the first vsync heard after the one before it was done, so frames of one
    /// steady cost are shown evenly by themselves. Frames whose cost wanders about a period
    /// are not: one makes its vsync and the next misses it, and they go up one period
    /// apart, then two, then one, in no order, which looks rougher than the same animation
    /// shown evenly at half the rate. So, as the Windows host does with its presents, a
    /// frame is started `frame_every()` periods after the one before it while the frames
    /// cost about that much -- by the vsyncs' own times, since one that passes while a
    /// frame is built is not heard -- and since dt runs from vsync to vsync the animations
    /// step by as many periods without being told. `debug.dil.divisor 0`: the first vsync
    /// heard, as before.
    divisor: FrameDivisor,
    /// the time of the vsync the last frame was started for
    used_vsync_time: f64,
    /// the display's period as the pacer last had it
    refresh: f64,
    /// when the frame before this one began, and whether this one follows it closely: one
    /// of a run (an animation, a drag)
    last: f64,
    in_run: bool,
    /// debug.dil.pace 1: a line a frame, as the Windows host's DIL_PACE
    pace_trace: PaceTrace,
    /// swaps that failed in a row, for a reason other than a lost context, and how long
    /// the next try waits
    swap_retry: rdil_core::pacing::PresentRetry,
    /// the window's size while the surface has not taken it yet, and the frames drawn to
    /// make it (draw_frame(), after the swap)
    chase: (i32, i32),
    chase_tries: i32,

    pacer: FramePacer,
    hint: PerfHint,
    damage: DamageTracker,
    /// the frame log and the debug switches, as every host's (rdil-ui's hostloop); the
    /// switches are system properties here (diag.rs)
    log: FrameLog,
    props: Props,

    started_ms: f64,
    first_shown: bool,
    /// idle_frame(): the queued closures the last windowless build left untaken, and
    /// whether one more build follows
    me_left: usize,
    me_again: bool,
    frames: i32,
    /// how light what is behind the status bar is, edge to edge; below 0 not known
    edge_lum: f32,

    // The activity's lifecycle as Application.state, mapped on Android: resumed
    // and focused is active, visible without focus is inactive, stopped is suspended (the
    // process may be killed from there).
    started: bool,
    resumed: bool,
    focused: bool,
}

fn lum(c: u32) -> f32 {
    0.2126 * (c & 0xFF) as f32 + 0.7152 * ((c >> 8) & 0xFF) as f32 + 0.0722 * ((c >> 16) & 0xFF) as f32
}

fn rgb(c: u32) -> (f32, f32, f32) {
    ((c & 0xFF) as f32 / 255.0, ((c >> 8) & 0xFF) as f32 / 255.0, ((c >> 16) & 0xFF) as f32 / 255.0)
}

impl AppLoop {
    fn current(&self) -> bool {
        is_current(self.id)
    }

    // ---- the window ----

    fn init_display(&mut self) {
        let current = self.current();
        let Some(w) = self.app.window() else { return };
        let Some(how) = self.egl.open(&w, current) else { return };
        self.damage.reset(); // a new surface: its buffers hold nothing yet
        self.swap_retry.shown(); // ...and has failed no swap: the last window's failures are not its own
        (self.me_left, self.me_again) = (0, false); // drawn frames take what is queued from here on
        self.sched.dirty = true;
        if how == Opened::New {
            self.new_context();
        }
    }

    /// The renderer and the fonts, while Android is still making the window
    /// (Egl::prepare()).
    fn prepare_display(&mut self) {
        if self.app.window().is_some() {
            return;
        }
        let t0 = now_seconds();
        let current = self.current();
        if self.egl.prepare(current) {
            self.new_context();
            logi(&format!("the renderer was started before the window came ({:.1} ms)", (now_seconds() - t0) * 1000.0));
        }
    }

    /// What a new context is given once, with or without a window: the fonts.
    fn new_context(&mut self) {
        set_draw_shared(|s| s.gl_keep_host_state = false); // this context is ours alone
        if !fonts::use_system_fonts(16.0 * config::scale()) {
            loge("no usable font in /system/fonts; rdil will not render text");
        }
        // the fonts the app bundled, before the first frame so every screen has them
        // at once; once
        rdil_ui::fontelems::load_bundled_fonts(Some(map_asset));
    }

    // ---- the frame ----

    /// What the frame asked of the next (DIL's take_frame_wants()).
    fn take_wants(&mut self, now: f64) {
        self.sched.take(self.cx.frame_wanted_in(), self.cx.fast_only(), now);
        // another frame straight after this one: hear when its vsync is
        if self.sched.next {
            vsync::ask();
        }
    }

    fn ctx(&self, dt: f32, display: Rect) -> Ctx {
        Ctx { scale: config::scale(), dt, bounds: config::safe_area(&self.cx, display), px: 1.0, time: self.cx.now_ms() / 1000.0, session: Default::default() }
    }

    /// A full frame's work up to what it drew.
    fn build_frame(&mut self, now: f64, dt: f32, display: Rect, why: Why) -> f64 {
        self.log.before_build(&mut self.cx.tree);
        let cx = &mut self.cx;
        // what finished off this thread, before the app's own callback and before the
        // screen is built, so what arrived is in this frame rather than the one after it
        rdil_core::post::run_posted(cx);
        rdil_core::frame::run_frame_tasks(cx);
        // the live inspector's requests, in a debug build (rdil_ui::inspect)
        rdil_ui::inspect::frame(cx, self.screen.as_deref_mut());
        rdil_core::timer::run_due_timers(cx);
        rdil_core::post::run_posted(cx);
        if let Some(f) = self.per_frame.as_mut() {
            f(cx);
        }
        // Picks up rotation and inset changes every few frames drawn; the command handler
        // also asks straight away when the window says something moved.
        activity::poll(cx, 30);
        config::push_screen(cx, display);

        let c = self.ctx(dt, display);
        self.cx.set_scale(c.scale);
        let mut dl = std::mem::take(&mut self.dl);
        self.cx.begin_drawn_frame(c.scale, display, &mut dl);
        phase::mark(Phase::HostBefore);
        let t0 = now_seconds();
        if let Some(s) = self.screen.as_deref_mut() {
            screen::set_window_screen_if(&mut self.cx, s.root(), DISPLAY.with(Cell::get));
            ime::poll(&mut self.cx, &c, s);
            s.build(&mut self.cx, &c, &mut dl);
        }
        let build_ms = (now_seconds() - t0) * 1000.0;
        self.cx.end_drawn_frame(c.time, &dl);
        self.dl = dl;
        phase::mark(Phase::End);
        self.log.built(build_ms, why, &self.dl);

        ime::notices(&mut self.cx);
        permissions::take_asked(&mut self.cx);
        // TalkBack's view of the screen, pushed only when it changed
        let pressed = self.screen.as_deref_mut().is_some_and(|s| crate::a11y_switch::push(&mut self.cx, &c, s));
        // The keys that frame routed go to the system now, as their handlers left them.
        self.finish_keys();
        self.take_wants(now);
        if pressed {
            (self.sched.next, self.sched.fast_next) = (true, false);
        }
        phase::mark(Phase::HostAfter);
        build_ms
    }

    fn finish_keys(&mut self) {
        let results = self.cx.tree.key_results();
        self.app.finish_held(|serial| results.iter().any(|r| r.serial == serial && r.accepted));
    }

    fn draw_frame(&mut self) {
        let _t = trace::scope("dil frame"); // a system trace's view of the whole frame
        let woken = std::mem::take(&mut self.sched.dirty);
        let was_posted = std::mem::take(&mut self.posted);
        let waited = self.wait_since > 0.0;
        self.used_vsync = vsync::heard(); // this frame is that vsync's (wait_vsync())
        self.used_vsync_time = vsync::last();
        self.wait_since = 0.0;
        let now = now_seconds();
        // the display's own period, not one learned from the frames (vsync::period())
        if vsync::period() > 0.0 {
            self.pacer.set_period(vsync::period());
        }
        // the vsync this frame follows, when the choreographer said; the wall clock
        // snapped to the period otherwise
        let dt = self.pacer.step(now, vsync::last());
        // (another rate -- 120 Hz to 60, a saver: what the frames cost is judged afresh)
        rdil_core::pacing::divisor_period(&mut self.divisor, &mut self.refresh, self.pacer.period());
        // one of a run: a tenth of a second after the last, or the divisor's own spacing
        // where that is longer (rdil_core::pacing::frame_in_run)
        self.in_run = self.last > 0.0 && rdil_core::pacing::frame_in_run(now - self.last, self.refresh, self.frame_every());
        self.last = now;
        self.log.paced(self.frame_every(), f64::from(dt) * 1000.0);
        // debug.dil.cost: every frame takes this much longer, for tests
        if self.props.cost_ms > 0.0 {
            let until = now + self.props.cost_ms / 1000.0;
            while now_seconds() < until {}
        }
        self.cx.begin_frame_time();
        self.frames += 1;
        let (fb_w, fb_h) = self.egl.size();
        if fb_w <= 0 || fb_h <= 0 {
            // Nothing to draw into yet, or any more. Nothing is asked of the next frame
            // either, or the loop would come straight back here: the command that gives the
            // surface a size earns the frame. That goes for a time asked for (a past `at`
            // left standing woke the loop at every vsync) and for what was asked between
            // frames, which nothing else takes while no frame is built.
            self.cx.take_tree_wants(self.cx.now_ms() / 1000.0);
            self.sched.drop_wants();
            return;
        }
        let display = Rect::new(0.0, 0.0, fb_w as f32, fb_h as f32);

        // Only fast animations asked for this frame -- a spinner turning -- and nothing
        // woke the loop or came due: last frame's draw list, with what they move rewritten,
        // instead of building the screen. Refused, it is built as any other.
        let due = self.sched.timed(now)
            // a deadline asked at a time, which "the next frame" hid (R18)
            || self.cx.frame_due_in().is_some_and(|ms| ms <= 0.5);
        let mut fast = false;
        if self.sched.may_fast(woken, due, (fb_w, fb_h), self.per_frame.is_some()) {
            let c = self.ctx(dt, display);
            let mut dl = std::mem::take(&mut self.dl);
            let f0 = now_seconds();
            fast = self.screen.as_deref_mut().is_some_and(|s| s.fast_frame(&mut self.cx, &c, &mut dl));
            self.dl = dl;
            self.log.fast_frame((now_seconds() - f0) * 1000.0, fast);
            if fast {
                // `at` stays the last full frame's, unless something sooner was asked
                self.cx.take_tree_wants(c.time);
                self.sched.take_fast(self.cx.frame_wanted_in(), self.cx.fast_only(), now);
                if self.sched.next {
                    vsync::ask();
                }
            }
        }
        let mut build_ms = 0.0;
        if !fast {
            let why = match (woken, was_posted, due) {
                (true, true, _) => Why::Post,
                (true, false, _) => Why::Msg,
                (false, _, true) => Why::Due,
                _ => Why::Asked,
            };
            build_ms = self.build_frame(now, dt, display, why);
            self.sched.fast_fb = (fb_w, fb_h);
            if self.log.force > 0 {
                (self.sched.next, self.sched.fast_next) = (true, false);
                vsync::ask();
                if self.log.force >= 2 {
                    self.damage.reset();
                }
            }
        }

        // What shows behind the status and navigation bars, where the screen is not laid
        // out: the theme's window colour, so a light app is not framed in black.
        let bg = screen::window_look(&self.cx).window; // 0xAABBGGRR
        let (gap_px, gap_rgb) = self.gap(bg, display);
        self.bar_icons(fast, bg, gap_px, gap_rgb, fb_w);

        // P14: what changed since the frame shown last -- the band's colour is part of
        // what was drawn, so a new one makes the whole frame new.
        // (the sequence is every host's: rdil-render's FrameDamage)
        let key = bg ^ gap_rgb.wrapping_mul(0x9E37_79B1) ^ ((gap_px as u32) << 20);
        let d0 = now_seconds();
        let fast_damage = fast.then(|| self.cx.tree.fast_frame_damage());
        let mut dmg = FrameDamage::begin(&mut self.damage, fast_damage, &self.dl, fb_w, fb_h, key);
        self.log.damage((now_seconds() - d0) * 1000.0);
        if dmg.unchanged() {
            // the screen already shows this frame: nothing to draw, nothing to swap, and
            // nothing swapped to wait on -- and it is on screen, for whoever waits to hear so
            dmg.skipped(&mut self.damage);
            self.cx.note_frame_shown();
            let now_ms = now_seconds() * 1000.0;
            self.log.skipped();
            self.log.tick(now_ms);
            self.tick_props(now_ms);
            self.hint.rest(now_ms);
            // the next frame waits for the vsync asked for above (or as long as a shown
            // one would have stayed up, when none comes)
            self.sched.beat = vsync::heard();
            self.sched.release();
            if self.sched.next {
                self.sched.hold(now + self.period() * f64::from(self.frame_every()));
            }
            self.trace(now, dt, waited, "skipped", 0.0);
            return;
        }
        self.sched.release();
        // Asking a buffer's age takes the buffer, and waits for one when the display has not
        // given one back yet: time that is not the frame's work (PerfHint), taken out of it
        // below.
        let age0 = now_seconds();
        let age = if self.props.s.partial { self.egl.buffer_age() } else { 0 };
        let waited_ms = (now_seconds() - age0) * 1000.0;
        dmg.age(&self.damage, age);
        let (need, all) = (dmg.need, dmg.all);
        if !all {
            self.egl.set_damage(need.gl_rect(fb_h));
        }

        use rdil_render::gpu::gl::{gl_begin, gl_begin_partial};
        let (r, g, b) = rgb(bg);
        let n = if all { [0, 0, fb_w, fb_h] } else { need.gl_rect(fb_h) };
        if all {
            gl_begin(fb_w, fb_h, r, g, b, 1.0);
        } else {
            gl_begin_partial(fb_w, fb_h, r, g, b, 1.0, n[0], n[1], n[2], n[3]);
        }
        if gap_px > 0 {
            // the band, where the frame redraws it
            let (x0, y0) = (n[0].max(0), n[1].max(fb_h - gap_px));
            let (x1, y1) = ((n[0] + n[2]).min(fb_w), (n[1] + n[3]).min(fb_h));
            if x1 > x0 && y1 > y0 {
                let (r, g, b) = rgb(gap_rgb);
                gl_begin_partial(fb_w, fb_h, r, g, b, 1.0, x0, y0, x1 - x0, y1 - y0);
            }
        }

        // only the damage is drawn when the buffer kept the rest; cleared above, by this
        // host (the band is another colour), so the backend clears nothing
        dmg.draw_begin(None);
        let gpu0 = now_seconds() * 1000.0;
        {
            let _t = trace::scope("gpu submit");
            rdil_render::gpu::render(&self.dl, fb_w, fb_h);
        }
        dmg.draw_end();
        let swap0 = now_seconds() * 1000.0;
        let shown = {
            let _t = trace::scope("swap");
            self.egl.swap(dmg.dirty().map(|r| r.gl_rect(fb_h)))
        };
        let swapped = now_seconds() * 1000.0;
        match shown {
            Swap::Shown => {
                self.swap_retry.shown();
                // On screen, for whoever waits to hear so: said by the host as it swaps,
                // where it used to be taken as shown by the start of the next frame --
                // which a swap that failed was too, and which left last_frame_ms() at
                // nothing on a phone.
                self.cx.note_frame_shown();
            }
            Swap::Lost => {
                // the context was lost after all: a new one, and everything uploads again
                logi("the GL context was lost; starting a new one");
                let current = self.current();
                self.egl.term(current);
                self.init_display();
                return;
            }
            Swap::Failed(why) => {
                // No buffer holds this frame, so nothing is known of any of them, and the
                // next frame is a whole one. Tried again at once the first time, then a
                // tenth of a second apart and from then on a second (PresentRetry) -- never
                // back to back, and never given up on: three tries at once and then nothing
                // left a window that took its first frame a moment late blank until
                // something else woke the loop.
                self.damage.reset();
                let wait = self.swap_retry.failed();
                // (said the first time, and once more when the tries go a second apart)
                if matches!(self.swap_retry.fails(), 1 | 5) {
                    loge(&format!("the frame was not shown (EGL error 0x{why:x})"));
                }
                // a whole build at that time (a time that has come is a frame due)
                // (What the frame asked of the next is dropped with it: read again at the
                // next turn of the loop, it brought the retry straight back.)
                self.cx.drop_frame_wants();
                self.sched.next = false;
                self.sched.fast_next = false;
                self.sched.at = self.sched.at.min(swapped / 1000.0 + wait);
                self.hint.rest(swapped);
                self.trace(now, dt, waited, "failed", swapped - swap0);
                return;
            }
        }

        // The surface takes a window's new size -- a rotation, a split screen -- only as a
        // frame is handed over, and says so only after: this frame was drawn at the old
        // one, and the display stretches it into the new window until the next.
        // NativeActivity reads the same size to decide whether to say the window was
        // resized, so that may never come; and a frame nothing changed in is not drawn. So
        // the next frame is asked for here, a whole one.
        if let Some(win) = self.app.window().map(|w| w.size()) {
            if win.0 <= 0 || win.1 <= 0 || win == (fb_w, fb_h) {
                self.chase_tries = 0;
            } else {
                // a few frames for each size the window takes, not for ever: a surface that
                // keeps a size of its own is left to
                if win != self.chase {
                    (self.chase, self.chase_tries) = (win, 0);
                }
                if self.chase_tries < 3 {
                    self.chase_tries += 1;
                    self.damage.reset();
                    self.sched.dirty = true;
                }
            }
        }
        if !std::mem::replace(&mut self.first_shown, true) {
            log_startup(swapped, self.started_ms);
        }
        // what the frame cost this thread: all of it but the wait for a buffer
        let work_ms = swapped - now * 1000.0 - waited_ms;
        self.log.shown(build_ms, swap0 - gpu0, swapped - swap0, !all, dmg.share(fb_w, fb_h));
        self.hint.frame(work_ms, self.pacer.period(), swapped);
        self.note_cost(work_ms / 1000.0);
        self.trace(now, dt, waited, if fast { "fast" } else { "shown" }, swapped - swap0);
        // While this stands still, components at rest and hidden ones skip their polls.
        if trace::enabled() {
            trace::counter("dil globals epoch", self.cx.globals_epoch() as i64);
        }
        self.log.tick(swapped);
        self.tick_props(swapped);
    }

    /// The debug switches, a few times a second in which frames are made (diag.rs).
    fn tick_props(&mut self, now_ms: f64) {
        self.props.tick(&mut self.cx, &self.dl, &mut self.log, now_ms);
        self.pace_trace.on = self.props.s.pace;
    }

    fn trace(&mut self, start: f64, dt: f32, waited: bool, what: &str, present_ms: f64) {
        let f = Paced { start, dt, waited, what, present_ms, next: self.sched.next, held: self.held() };
        self.pace_trace.frame("rdilapp", f);
    }

    /// Every how many periods a frame is started (the divisor, unless switched off).
    fn frame_every(&self) -> u32 {
        if self.props.s.divisor { self.divisor.divisor() } else { 1 }
    }

    /// A frame took `seconds` of this thread to make. Of a run of frames (an animation, a
    /// drag): the divisor is judged again -- a frame on its own, after a quiet spell, says
    /// nothing about whether frames can keep up.
    fn note_cost(&mut self, seconds: f64) {
        if !self.props.s.divisor || !self.props.pace_vsync {
            return;
        }
        // (A frame started at its vsync that took all but the whole period is still shown at
        // the next one -- measured: 15 ms of cost on a 16.7 ms display, every vsync made --
        // so only frames past a period take the next divisor.)
        rdil_core::pacing::note_frame_cost(&mut self.divisor, self.in_run, self.refresh, seconds, Some(1.0), "rdil");
    }

    /// What arrived off the frame thread, with no window to draw a frame into -- the app
    /// is off screen, behind the home screen or another app, and may well go on working
    /// there (a player, a download, a link kept open by a foreground service). The loop
    /// draws nothing then, and used to run nothing either: posted work and due timers
    /// waited for the app to come back to the front. As the Windows host does for a
    /// minimised window, they run when something wakes the loop or a time they asked for
    /// comes, and the loop sleeps until the next of those. No screen is built: what it
    /// shows is worked out when there is a window again.
    fn idle_frame(&mut self) {
        let now = now_seconds();
        self.posted = false;
        // a task asking for the next frame is looked at again a period later, not at once
        let p = self.period();
        rdil_ui::hostloop::idle_frame(&mut self.cx, self.screen.as_deref_mut(), &mut self.sched, now, p);
        // What a callback queued for its screen (`self.me().with(..)`: a network answer's
        // handler) runs in a built frame, and there is none to draw: the screen is built
        // without one, as at Stop, or the handler waited for the app to come back -- and
        // with it whatever it would have started (the next request of a chain). Once more
        // after closures ran, for what a holder reads of a held component. Closures nobody
        // took (their component is gone) earn no build of their own: only a new one does.
        let waiting = rdil_ui::me::pending(&mut self.cx);
        if waiting != self.me_left || self.me_again {
            self.frame_without_surface();
            let left = rdil_ui::me::pending(&mut self.cx);
            self.me_again = left < waiting;
            self.me_left = left;
            let wanted = self.cx.frame_wanted_in();
            self.sched.take_idle(wanted, now, p);
        }
    }

    /// Full screen, or with only the navigation bar hidden, the band above the safe area (a
    /// camera cutout's, or the status bar's) takes ApplicationWindow's topGapColor when one
    /// is set; a translucent one shows over the window's colour. Its height and colour.
    fn gap(&self, bg: u32, display: Rect) -> (i32, u32) {
        use screen::platform;
        let color = if activity::immersive() || platform::hide_navigation(&self.cx) { platform::top_gap_color(&self.cx) } else { 0 };
        let px = if color != 0 { (config::safe_area(&self.cx, display).y + 0.5) as i32 } else { 0 };
        if px <= 0 {
            return (0, 0);
        }
        let a = color >> 24;
        let over = [0, 8, 16].iter().map(|s| (((color >> s & 0xFF) * a + (bg >> s & 0xFF) * (255 - a) + 127) / 255) << s).sum();
        (px, over)
    }

    /// The bars' icons follow what is behind them: dark over a light app. Edge to edge that
    /// is the app's own drawing -- a header reaching up to the top edge -- read from the
    /// frame itself, where the clock is and where the battery is, on a frame that drew it
    /// all (a fast frame keeps the last answer).
    fn bar_icons(&mut self, fast: bool, bg: u32, gap_px: i32, gap_rgb: u32, fb_w: i32) {
        let bar_px = activity::insets().top;
        let l = if screen::platform::edge_to_edge(&self.cx) && bar_px > 0 {
            if !fast || self.edge_lum < 0.0 {
                let at = |x: f32| lum(solid_color_at(&self.dl, Vec2::new(fb_w as f32 * x, bar_px as f32 * 0.5), bg));
                self.edge_lum = (at(0.1) + at(0.9)) * 0.5;
            }
            self.edge_lum
        } else {
            self.edge_lum = -1.0;
            lum(if gap_px > 0 { gap_rgb } else { bg })
        };
        activity::set_light_system_bars(l >= 128.0);
    }

    /// One frame with nothing to draw it into, run the moment the app is stopped: without
    /// it a screen's onSuspended -- its chance to save before Android may kill the process
    /// -- would only run once the app came back, if it ever did.
    fn frame_without_surface(&mut self) {
        let Some(screen) = self.screen.as_deref_mut() else { return };
        let (w, h) = self.sched.fast_fb;
        if w <= 0 || h <= 0 {
            return; // stopped before its first frame
        }
        let display = Rect::new(0.0, 0.0, w as f32, h as f32);
        let bounds = config::safe_area(&self.cx, display);
        let c = Ctx { scale: config::scale(), dt: 0.0, bounds, px: 1.0, time: self.cx.now_ms() / 1000.0, session: Default::default() };
        let mut dl = DrawList::new();
        self.cx.begin_drawn_frame(c.scale, display, &mut dl);
        screen.build(&mut self.cx, &c, &mut dl);
        self.cx.end_drawn_frame(c.time, &dl);
        self.finish_keys();
        rdil_ui::settings::flush(&mut self.cx); // whatever onSuspended persisted, on disk now
    }

    // ---- the loop's sleep ----

    fn held(&self) -> bool {
        self.sched.held(now_seconds())
    }

    fn frame_due(&self) -> bool {
        self.egl.ready() && self.sched.due(now_seconds())
    }

    /// Whether the frame that is due waits for a vsync still: see `used_vsync`. With a
    /// divisor, for one that many periods after the last frame's (half a period short of
    /// it, for the clock's jitter).
    fn wait_vsync(&mut self) -> bool {
        if !self.props.pace_vsync {
            return false;
        }
        let k = self.frame_every();
        if vsync::heard() != self.used_vsync && (k <= 1 || vsync::last() - self.used_vsync_time >= (f64::from(k) - 0.5) * self.period()) {
            return false;
        }
        let now = now_seconds();
        if self.wait_since <= 0.0 {
            self.wait_since = now;
        }
        now < self.wait_limit() && vsync::ask()
    }

    /// When a frame waiting for its vsync is drawn anyway.
    fn wait_limit(&self) -> f64 {
        self.wait_since + 2.0 * self.period() * f64::from(self.frame_every())
    }

    fn period(&self) -> f64 {
        if self.pacer.period() > 0.0 { self.pacer.period() } else { 1.0 / 60.0 }
    }

    /// How long the loop may sleep: not at all when a frame is due, until the time the last
    /// frame asked to be woken at, or (-1) until something happens.
    /// (The schedule's, by this host's clock. Before the first frame there is nothing to
    /// do without a window; after it, the posted work and the timers: idle_frame().)
    fn sleep_ms(&self) -> i32 {
        if !self.egl.ready() && !self.first_shown {
            return -1;
        }
        self.sched.sleep_ms(now_seconds()).map_or(-1, |ms| ms as i32)
    }

    // ---- the activity's commands ----

    fn push_lifecycle(&mut self) {
        // the process's state belongs to the newest instance: an old one stopping after a
        // new one started says nothing
        if !self.current() {
            return;
        }
        let s = if !self.started {
            State::Suspended
        } else if self.resumed && self.focused {
            State::Active
        } else {
            State::Inactive
        };
        let cx = &mut self.cx;
        let was = screen::app::state(cx);
        screen::app::set_state(cx, s);
        let active = s == State::Active;
        ACTIVE.with(|a| a.set(active));
        let became = active && was != State::Active;
        if became {
            screen::clipboard::poll(cx); // another app may have copied something meanwhile
        }
        if !active {
            rdil_ui::settings::flush(cx); // Android may kill the process from here on
        }
        permissions::on_lifecycle(cx, active, became);
        activity::reapply_keep_awake(active); // leaving the foreground always drops the flag
        if became {
            run_resume_hooks(cx);
        }
    }

    fn on_cmd(&mut self, cmd: Cmd) {
        // Every command can change what is on screen -- a window, a size, a lifecycle state
        // a screen shows -- so each earns a frame.
        self.sched.dirty = true;
        match cmd {
            Cmd::InitWindow => self.init_display(),
            Cmd::TermWindow => {
                let current = self.current();
                self.egl.park(current); // the context stays for the next window
            }
            // the window or the part of it the activity may use moved: the insets now
            // rather than a few frames from now, since there may not be a few frames
            Cmd::WindowResized | Cmd::ContentRectChanged => {
                activity::refresh_insets();
                self.damage.reset(); // drawn whole, and so shown: see draw_frame(), after the swap
            }
            // The system wants the window drawn again -- it was resized, or what it held is
            // gone. A frame nothing changed in would not be drawn, so the next is a whole one.
            Cmd::WindowRedrawNeeded => self.damage.reset(),
            // rotation, dark mode, the font-size and display-size settings: the manifest's
            // configChanges keeps the activity alive through them
            Cmd::ConfigChanged => {
                config::refresh(&mut self.cx, true);
                activity::refresh_insets();
                self.damage.reset(); // a rotation: as for a resize
            }
            Cmd::Start => {
                self.started = true;
                self.push_lifecycle();
            }
            Cmd::Resume => {
                self.resumed = true;
                self.push_lifecycle();
            }
            Cmd::GainedFocus => {
                self.focused = true;
                self.push_lifecycle();
            }
            Cmd::LostFocus => {
                self.focused = false;
                self.push_lifecycle();
            }
            Cmd::Pause => {
                self.resumed = false;
                self.push_lifecycle();
            }
            Cmd::Stop => {
                self.started = false;
                if self.current() {
                    self.push_lifecycle();
                    self.frame_without_surface();
                }
            }
            Cmd::SaveState => {
                rdil_ui::settings::flush(&mut self.cx);
                // Instance state, kept by the system for a task it kills and brings back (a
                // Navigator with `persist`). Nothing asked for it, nothing is written.
                if let Some(b) = rdil_ui::settings::save_state(&self.cx).filter(|b| !b.is_empty()) {
                    self.app.save_state(b);
                }
            }
            // the system wants memory back: the caches rdil can rebuild go
            Cmd::LowMemory => screen::app::low_memory(&mut self.cx),
            Cmd::InputChanged | Cmd::Destroy => {}
        }
    }

    /// Every pointer goes to the runtime. A key it has a name for is held until the next
    /// frame has routed it; the rest the system has.
    fn take_input(&mut self) {
        // an instance a newer activity has replaced hears nothing
        let hears = self.egl.ready() && self.current();
        while let Some(i) = self.app.next_input() {
            self.sched.dirty = true;
            let Input::Event(e) = i else { continue }; // the input method has it: Back closes the keyboard
            if !hears {
                continue;
            }
            if let Some(k) = e.key() {
                if let Some(serial) = input::key(&mut self.cx.tree, &k) {
                    e.hold(serial);
                }
            } else if let Some(m) = e.motion() {
                input::forward_motion(&mut self.cx.tree, &m);
                e.finish(true);
            }
        }
    }

    /// Runs until the activity is destroyed.
    fn run(&mut self) {
        self.prepare_display();
        loop {
            // Sleep until something happens or the screen's next change is due; then take
            // everything that is waiting before drawing. A replaced instance only waits
            // for its destroy.
            self.sched.beat = vsync::heard();
            let mut timeout = self.sleep_ms();
            // a frame is due: it starts at the next vsync, whose callback ends the sleep
            if timeout == 0 && self.egl.ready() && self.wait_vsync() {
                let ms = (self.wait_limit() - now_seconds()) * 1000.0;
                timeout = if ms > 1.0 { ms.ceil() as i32 } else { 1 };
            }
            // Kept on the bigger cores for a while after a heavy frame: the sleep ends when
            // that does, so a thread gone idle is let go (PerfHint).
            if let Some(kept) = self.hint.kept_until() {
                let ms = kept - now_seconds() * 1000.0;
                let k = if ms > 1.0 { ms.ceil() as i32 + 1 } else { 1 };
                if timeout < 0 || timeout > k {
                    timeout = k;
                }
            }
            if !self.current() {
                timeout = -1;
            }
            while let Some(s) = self.app.poll(timeout) {
                match s {
                    Source::Cmd => {
                        if let Some(cmd) = self.app.next_cmd() {
                            self.app.begin(cmd);
                            self.on_cmd(cmd);
                            self.app.end(cmd);
                        }
                    }
                    Source::Input => self.take_input(),
                }
                if self.app.destroy_requested() {
                    return;
                }
                timeout = 0;
            }
            if activity::take_wake() {
                self.sched.dirty = true;
                self.posted = true;
            }
            if !self.current() {
                continue;
            }
            self.sched.beat = vsync::heard();
            self.hint.rest(now_seconds() * 1000.0);
            if !self.egl.ready() {
                // no window: the posted work and the timers alone (idle_frame()), once the
                // app has shown a frame
                if self.first_shown && self.sched.due(now_seconds()) {
                    self.idle_frame();
                }
                continue;
            }
            // something those ran wants a frame (asked for outside one)
            self.sched.asked_between_frames(self.cx.frame_wanted_in(), now_seconds());
            if self.frame_due() && !self.wait_vsync() {
                self.draw_frame();
            }
        }
    }
}

// ---- resume hooks ------------------------------------------------------------------------------------

thread_local! {
    static ON_RESUME: std::cell::RefCell<Vec<fn(&mut Cx)>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Called on the frame thread each time the activity comes back to the foreground, the
/// first time included: where a notification tapped while the app was away is picked up.
/// The same one twice is one.
pub fn add_resume_hook(f: fn(&mut Cx)) {
    ON_RESUME.with(|h| {
        let mut h = h.borrow_mut();
        if !h.iter().any(|g| std::ptr::fn_addr_eq(*g, f)) {
            h.push(f);
        }
    });
}

fn run_resume_hooks(cx: &mut Cx) {
    for f in ON_RESUME.with(|h| h.borrow().clone()) {
        f(cx);
    }
}

// ---- assets ----------------------------------------------------------------------------------------------

/// A file packed under assets/, on any thread.
pub fn read_asset(path: &str) -> Option<Vec<u8>> {
    glue::activity()?.assets.read(path)
}

/// The same where it is: a font is stored, not deflated, so it is the APK's own pages.
fn map_asset(path: &str) -> Option<&'static [u8]> {
    glue::activity()?.assets.map(path)
}

// ---- Application --------------------------------------------------------------------------------------------

/// What `main` is handed (DIL's dil::Application): the platform is up, the settings store is
/// open. `run` builds the screen and runs until the activity is destroyed.
pub struct Application {
    l: Box<AppLoop>,
}

impl Application {
    /// Builds the screen and runs until the activity is destroyed; the exit code.
    pub fn run<S: Component>(&mut self) -> i32 {
        self.run_(|cx| Box::new(S::new_root(cx)), None)
    }

    /// The same, calling `per_frame` at the top of every frame that is built.
    pub fn run_with<S: Component>(&mut self, per_frame: impl FnMut(&mut Cx) + 'static) -> i32 {
        self.run_(|cx| Box::new(S::new_root(cx)), Some(Box::new(per_frame)))
    }

    /// The context, for what an app does before run() (an image provider, a setting).
    pub fn with_cx<R>(&mut self, f: impl FnOnce(&mut Cx) -> R) -> R {
        f(&mut self.l.cx)
    }

    /// dp -> px for this display.
    pub fn scale(&self) -> f32 {
        config::scale()
    }

    /// Draw one more frame as soon as the loop can.
    pub fn request_frame(&self) {
        activity::wake();
    }

    /// Asks the activity to finish, the way Back does when nothing took it.
    pub fn quit(&self) {
        quit();
    }

    fn run_(&mut self, make: impl FnOnce(&mut Cx) -> Box<dyn AnyComponent>, per_frame: Option<Box<dyn FnMut(&mut Cx)>>) -> i32 {
        // The screen, built now: building it is when its `persist property`s are read
        // back, and the settings store is open by here.
        let l = &mut *self.l;
        l.screen = Some(make(&mut l.cx));
        l.per_frame = per_frame;
        l.run();
        0
    }
}

/// Draw one more frame as soon as the loop can, from any thread.
pub fn request_frame_from_anywhere() {
    activity::wake();
}

/// The app ends: the activity finishes.
pub fn quit() {
    if let Some(a) = glue::activity() {
        a.finish();
    }
}

/// DIL's android_main and AppHost::enter: the platform up on the glue's thread, then
/// `main(app)`. `init` is the app's `dil_init_modules` (D60).
pub fn start(init: fn(&mut Cx), main: impl FnOnce(&mut Application) -> i32) -> ExitCode {
    let started_ms = now_seconds() * 1000.0;
    crate::diag::install();
    let Some(app) = glue::take_app() else {
        loge("start: this is not the activity's thread");
        return ExitCode::FAILURE;
    };
    crate::debug_wait::hold(); // debug.dil.wait, in a debug build

    let id = activity::new_instance();
    activity::attach();
    activity::forget_keep_awake();
    crate::a11y_switch::init();

    let mut cx = Cx::new();
    // this host says when a frame is on screen (draw_frame(), as it swaps)
    cx.host_notes_frames_shown();
    // posted work from another thread, and a picture decoded on a worker, wake the loop
    PostHost::posted(&mut cx).set_wake(activity::wake);
    rdil_ui::pictures::set_host_wake(Some(Arc::new(activity::wake)));
    rdil_ui::pictures::set_asset_reader(Some(read_asset));
    crate::platform::install(&mut cx);
    crate::pick::install(&mut cx);
    ime::install_drag(&mut cx);
    // Where `persist property` keeps what survives a restart: opened before any screen is
    // built. And what the system kept for a task it killed and restored.
    let file = format!("{}/dil.settings", activity::files_dir());
    rdil_ui::settings::open(&mut cx, &file);
    logi(&format!("settings: {file} ({})", if rdil_ui::settings::loaded(&cx) { "loaded" } else { "new" }));
    let kept = app.saved_state();
    if !kept.is_empty() {
        rdil_ui::settings::set_restored_state(&mut cx, &kept);
    }
    config::refresh(&mut cx, true);
    config::follow_system_languages();
    init(&mut cx);

    let l = AppLoop {
        id,
        app,
        cx,
        screen: None,
        per_frame: None,
        dl: DrawList::new(),
        egl: Egl::default(),
        sched: FrameSchedule::new(),
        posted: false,
        used_vsync: 0,
        wait_since: 0.0,
        divisor: FrameDivisor::new(),
        used_vsync_time: 0.0,
        refresh: 0.0,
        last: 0.0,
        in_run: false,
        pace_trace: PaceTrace::default(),
        swap_retry: Default::default(),
        chase: (0, 0),
        chase_tries: 0,
        pacer: FramePacer::new(),
        hint: PerfHint::default(),
        damage: DamageTracker::default(),
        log: FrameLog::default(),
        props: Props::default(),
        started_ms,
        first_shown: false,
        me_left: 0,
        me_again: false,
        frames: 0,
        edge_lum: -1.0,
        started: false,
        resumed: false,
        focused: false,
    };
    let mut app = Application { l: Box::new(l) };
    let rc = main(&mut app);

    // The activity is being destroyed: the GL names go while their context is there. The
    // screen's onDestruction does not run, as in DIL: the process may live on with another
    // activity's.
    let current = app.l.current();
    app.l.egl.term(current);
    if current {
        rdil_ui::settings::flush(&mut app.l.cx); // (a newer instance has its own by now)
    }
    if rc == 0 { ExitCode::SUCCESS } else { ExitCode::from(rc.clamp(0, 255) as u8) }
}
