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
use crate::diag::{DebugProps, FrameLog, PerfHint, Why, log_startup};
use crate::surface::{Egl, Opened};
use crate::{config, fonts, ime, input, loge, logi, permissions};
use rdil_core::trace;
use rdil_core::{PostHost, TimerHost};
use rdil_render::draw::{ClipRect, DamageTracker, DrawList, Vec2, set_draw_shared, solid_color_at};
use rdil_sys::android::glue::{self, App, Cmd, Input, Source};
use rdil_sys::android::ndk::{now_seconds, vsync};
use rdil_ui::phase::{self, Phase};
use rdil_ui::registry::AnyComponent;
use rdil_ui::screen::{self, app::State};
use rdil_ui::{Component, Ctx, Cx, Rect};
use std::cell::Cell;
use std::process::ExitCode;
use std::sync::Arc;

const NEVER: f64 = f64::INFINITY;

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

    dirty: bool,
    next: bool,
    /// monotonic seconds; NEVER for no time
    at: f64,
    /// A frame that changed nothing on screen is not swapped, and the swap is what held the
    /// loop to the display: an animation nobody can see then rebuilt the screen back to
    /// back, a whole core. So a skipped frame that wants the next holds it until the next
    /// vsync is heard, or a period has passed.
    hold_until: f64,
    hold_vsync: u32,
    /// only fast animations asked for the next frame, and the size the last full frame was
    /// built for
    fast_next: bool,
    fast_fb: (i32, i32),

    pacer: rdil_core::pacing::FramePacer,
    hint: PerfHint,
    damage: DamageTracker,
    log: FrameLog,
    props: DebugProps,

    started_ms: f64,
    first_shown: bool,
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

/// A rectangle in GL's rows, which count from the bottom.
fn gl_rect(r: &ClipRect, fb_h: i32) -> [i32; 4] {
    let x = r.x0.floor() as i32;
    [x, fb_h - r.y1.ceil() as i32, r.x1.ceil() as i32 - x, r.y1.ceil() as i32 - r.y0.floor() as i32]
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
        self.dirty = true;
        if how == Opened::New {
            set_draw_shared(|s| s.gl_keep_host_state = false); // this context is ours alone
            if !fonts::use_system_fonts(16.0 * config::scale()) {
                loge("no usable font in /system/fonts; rdil will not render text");
            }
            // the fonts the app bundled, before the first frame so every screen has them
            // at once; once
            rdil_ui::fontelems::load_bundled_fonts(Some(map_asset));
        }
    }

    // ---- the frame ----

    /// What the frame asked of the next (DIL's take_frame_wants()).
    fn take_wants(&mut self, now: f64) {
        self.fast_next = self.cx.fast_only();
        (self.next, self.at) = match self.cx.frame_wanted_in() {
            Some(ms) if ms <= 0.5 => (true, NEVER),
            Some(ms) => (false, now + ms / 1000.0),
            None => (false, NEVER),
        };
        // another frame straight after this one: hear when its vsync is
        if self.next {
            vsync::ask();
        }
    }

    fn ctx(&self, dt: f32, display: Rect) -> Ctx {
        Ctx { scale: config::scale(), dt, bounds: config::safe_area(&self.cx, display), px: 1.0, time: self.cx.now_ms() / 1000.0, session: Default::default() }
    }

    /// A full frame's work up to what it drew.
    fn build_frame(&mut self, now: f64, dt: f32, display: Rect, why: Why) -> f64 {
        if self.log.force >= 3 {
            self.cx.tree.relayout_all();
            self.cx.tree.repaint_all();
        }
        phase::begin();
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
            (self.next, self.fast_next) = (true, false);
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
        let woken = std::mem::take(&mut self.dirty);
        let now = now_seconds();
        // the vsync this frame follows, when the choreographer said; the wall clock
        // snapped to the period otherwise
        let dt = self.pacer.step(now, vsync::last());
        self.cx.begin_frame_time();
        self.frames += 1;
        let (fb_w, fb_h) = self.egl.size();
        if fb_w <= 0 || fb_h <= 0 {
            return;
        }
        let display = Rect::new(0.0, 0.0, fb_w as f32, fb_h as f32);

        // Only fast animations asked for this frame -- a spinner turning -- and nothing
        // woke the loop or came due: last frame's draw list, with what they move rewritten,
        // instead of building the screen. Refused, it is built as any other.
        let due = self.at < NEVER && now >= self.at
            // a deadline asked at a time, which "the next frame" hid (R18)
            || self.cx.frame_due_in().is_some_and(|ms| ms <= 0.5);
        let mut fast = false;
        if self.fast_next && !woken && !due && self.per_frame.is_none() && (fb_w, fb_h) == self.fast_fb {
            let c = self.ctx(dt, display);
            let mut dl = std::mem::take(&mut self.dl);
            fast = self.screen.as_deref_mut().is_some_and(|s| s.fast_frame(&mut self.cx, &c, &mut dl));
            self.dl = dl;
            if fast {
                self.log.fast += 1;
                // `at` stays the last full frame's, unless something sooner was asked
                let at = self.at;
                self.cx.take_tree_wants(c.time);
                self.take_wants(now);
                self.at = self.at.min(at);
            } else {
                self.log.refused += 1;
            }
        }
        let mut build_ms = 0.0;
        if !fast {
            build_ms = self.build_frame(now, dt, display, if woken { Why::Woke } else if due { Why::Due } else { Why::Asked });
            self.fast_fb = (fb_w, fb_h);
            if self.log.force > 0 {
                (self.next, self.fast_next) = (true, false);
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
        let key = bg ^ gap_rgb.wrapping_mul(0x9E37_79B1) ^ ((gap_px as u32) << 20);
        let d0 = now_seconds();
        let (changed, all) = if fast { self.damage.known(self.cx.tree.fast_frame_damage()) } else { self.damage.frame(&self.dl, fb_w, fb_h, key) };
        if !fast {
            self.log.damage_sum += (now_seconds() - d0) * 1000.0;
        }
        if !all && changed.empty() {
            // the screen already shows this frame: nothing to draw, nothing to swap, and
            // nothing swapped to wait on
            self.damage.not_shown();
            self.log.skipped += 1;
            self.log.tick(now_seconds() * 1000.0);
            if self.next {
                let p = if self.pacer.period() > 0.0 { self.pacer.period() } else { 1.0 / 60.0 };
                self.hold_until = now + p;
                self.hold_vsync = vsync::heard();
            }
            return;
        }
        self.hold_until = 0.0;
        let age = if self.props.partial { self.egl.buffer_age() } else { 0 };
        let (need, all) = if all { (ClipRect::default(), true) } else { self.damage.for_age(age) };
        if !all {
            self.log.partial += 1;
            self.egl.set_damage(gl_rect(&need, fb_h));
        }
        self.log.area += if all { 1.0 } else { ((need.x1 - need.x0) * (need.y1 - need.y0)) as f64 / (fb_w as f64 * fb_h as f64) };

        use rdil_render::gpu::gl::{gl_begin, gl_begin_partial};
        let (r, g, b) = rgb(bg);
        let n = if all { [0, 0, fb_w, fb_h] } else { gl_rect(&need, fb_h) };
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

        // only the damage is drawn when the buffer kept the rest; cleared above
        set_draw_shared(|s| {
            s.partial = !all;
            s.damage = need;
            s.partial_clear = false;
        });
        let gpu0 = now_seconds() * 1000.0;
        {
            let _t = trace::scope("gpu submit");
            rdil_render::gpu::render(&self.dl, fb_w, fb_h);
        }
        set_draw_shared(|s| {
            s.partial = false;
            s.partial_clear = true;
        });
        let swap0 = now_seconds() * 1000.0;
        let shown = {
            let _t = trace::scope("swap");
            self.egl.swap(if all { None } else { Some(gl_rect(&changed, fb_h)) })
        };
        let swapped = now_seconds() * 1000.0;
        if !shown {
            // the context was lost after all: a new one, and everything uploads again
            logi("the GL context was lost; starting a new one");
            let current = self.current();
            self.egl.term(current);
            self.init_display();
            return;
        }
        if !std::mem::replace(&mut self.first_shown, true) {
            log_startup(swapped, self.started_ms);
        }
        self.log.add(build_ms, swap0 - gpu0, swapped - swap0);
        self.hint.frame(swapped - now * 1000.0, self.pacer.period(), swapped);
        // While this stands still, components at rest and hidden ones skip their polls.
        if trace::enabled() {
            trace::counter("dil globals epoch", self.cx.globals_epoch() as i64);
        }
        self.log.tick(swapped);
        self.props.tick(&mut self.cx, &self.dl);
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
        let (w, h) = self.fast_fb;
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
        self.hold_until > 0.0 && vsync::heard() == self.hold_vsync && now_seconds() < self.hold_until
    }

    fn frame_due(&self) -> bool {
        self.egl.ready() && (self.dirty || (self.next && !self.held()) || (self.at < NEVER && now_seconds() >= self.at))
    }

    /// How long the loop may sleep: not at all when a frame is due, until the time the last
    /// frame asked to be woken at, or (-1) until something happens.
    fn sleep_ms(&self) -> i32 {
        if !self.egl.ready() {
            return -1;
        }
        if self.dirty {
            return 0;
        }
        // held after a skipped frame: until the vsync callback wakes the loop or the period
        // runs out, and never past `at`
        let until = if !self.next { self.at } else if self.held() { self.hold_until } else { return 0 };
        let soonest = until.min(self.at);
        if soonest >= NEVER {
            return -1;
        }
        ((soonest - now_seconds()) * 1000.0).ceil().clamp(0.0, 3_600_000.0) as i32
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
        self.dirty = true;
        match cmd {
            Cmd::InitWindow => self.init_display(),
            Cmd::TermWindow => {
                let current = self.current();
                self.egl.park(current); // the context stays for the next window
            }
            // the window or the part of it the activity may use moved: the insets now
            // rather than a few frames from now, since there may not be a few frames
            Cmd::WindowResized | Cmd::ContentRectChanged => activity::refresh_insets(),
            // rotation, dark mode, the font-size and display-size settings: the manifest's
            // configChanges keeps the activity alive through them
            Cmd::ConfigChanged => {
                config::refresh(&mut self.cx, true);
                activity::refresh_insets();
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
            Cmd::WindowRedrawNeeded | Cmd::InputChanged | Cmd::Destroy => {}
        }
    }

    /// Every pointer goes to the runtime. A key it has a name for is held until the next
    /// frame has routed it; the rest the system has.
    fn take_input(&mut self) {
        // an instance a newer activity has replaced hears nothing
        let hears = self.egl.ready() && self.current();
        while let Some(i) = self.app.next_input() {
            self.dirty = true;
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
        loop {
            // Sleep until something happens or the screen's next change is due; then take
            // everything that is waiting before drawing. A replaced instance only waits
            // for its destroy.
            let mut timeout = if self.current() { self.sleep_ms() } else { -1 };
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
                self.dirty = true;
            }
            if !self.current() {
                continue;
            }
            // something those ran wants a frame (asked for outside one)
            if let Some(ms) = self.cx.frame_wanted_in() {
                if ms <= 0.5 { self.next = true } else { self.at = self.at.min(now_seconds() + ms / 1000.0) }
            }
            if self.frame_due() {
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
        dirty: true,
        next: false,
        at: NEVER,
        hold_until: 0.0,
        hold_vsync: 0,
        fast_next: false,
        fast_fb: (0, 0),
        pacer: rdil_core::pacing::FramePacer::new(),
        hint: PerfHint::default(),
        damage: DamageTracker::default(),
        log: FrameLog::default(),
        props: DebugProps::default(),
        started_ms,
        first_shown: false,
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
