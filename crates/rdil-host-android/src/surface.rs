//! EGL as the frame loop uses it (DIL's dil_app_android.cpp, "EGL"): a window's surface
//! and the context, and the context kept while there is no window.
//!
//! The window goes when the app leaves the screen, and the context stays, current with no
//! window (EGL_KHR_surfaceless_context) or on a 1 x 1 pbuffer. Coming back then needs a
//! surface and nothing else: the pictures and glyph pages are still there to draw.

use crate::{loge, logi};
use rdil_render::gpu;
use rdil_sys::android::egl::{self, Context, Damage, Display, Surface};
use rdil_sys::android::glue::Window;

#[derive(Default)]
pub(crate) struct Egl {
    display: Option<Display>,
    context: Option<Context>,
    surface: Option<Surface>,
    /// what the context is current on while there is no window
    parked: Option<Surface>,
    surfaceless: bool,
    pub(crate) damage: Damage,
}

/// What became of a frame handed to the display ([`Egl::swap`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Swap {
    Shown,
    /// the context was lost after all (the system reclaimed it, the GPU was reset)
    Lost,
    /// not shown for another reason, EGL's error: a window on its way out, a buffer that
    /// could not be had
    Failed(i32),
}

/// What [`Egl::open`] did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Opened {
    /// a new context: everything uploads again
    New,
    /// the one that was kept
    Kept,
}

impl Egl {
    /// A surface to draw into.
    pub(crate) fn ready(&self) -> bool {
        self.surface.is_some()
    }

    /// For a window that has come: the context kept while there was none (park()) or made
    /// before the first (prepare()), else a new one. None when there is none to be had,
    /// with everything torn down.
    pub(crate) fn open(&mut self, w: &Window<'_>, current: bool) -> Option<Opened> {
        if self.context.is_some() && self.resume(w, current) {
            return Some(Opened::Kept);
        }
        self.start(Some(w), current).then_some(Opened::New)
    }

    /// Before the first window comes. Android makes the activity's window on its own
    /// thread while this one waits in the loop, and everything here but the surface needs
    /// no window: done now, the first frame waits for a surface and nothing else, where it
    /// used to start with the display, the context and the renderer's shaders (as the
    /// Windows host makes its device while its window is made). True when a context was
    /// made, which holds nothing yet. Where one cannot be current without a window (no
    /// surfaceless context and no pbuffer for the config) nothing is kept, and the
    /// window's arrival does it all, as before.
    pub(crate) fn prepare(&mut self, current: bool) -> bool {
        self.context.is_none() && current && self.start(None, current)
    }

    /// The display, the context and rdil's renderer in it. With a window: current on a
    /// surface for it, ready to draw. Without one: current on nothing
    /// (EGL_KHR_surfaceless_context) or on a 1 x 1 pbuffer, exactly as park() leaves a
    /// context whose window went -- resume() then only has to make the surface. False,
    /// with everything torn down, when it cannot be had.
    fn start(&mut self, w: Option<&Window<'_>>, current: bool) -> bool {
        self.start_(w, current).is_some()
    }

    fn start_(&mut self, w: Option<&Window<'_>>, current: bool) -> Option<()> {
        let fail = |why: &str, me: &mut Egl| {
            loge(why);
            me.term(current);
            None
        };
        let d = match Display::open() {
            Ok(d) => d,
            Err(why) => return fail(why, self),
        };
        self.display = Some(d);
        self.surfaceless = d.has("EGL_KHR_surfaceless_context");
        self.context = d.context();
        if let Some(w) = w {
            self.surface = d.window_surface(w);
            let (Some(s), Some(c)) = (self.surface, self.context) else { return fail("EGL surface/context creation failed", self) };
            if !d.make_current(Some(s), c) {
                return fail("the EGL context could not be made current", self);
            }
            d.swap_interval(1);
        } else {
            let Some(c) = self.context else { return fail("EGL context creation failed", self) };
            let mut kept = self.surfaceless && d.make_current(None, c);
            if !kept {
                self.parked = d.pbuffer();
                kept = self.parked.is_some() && d.make_current(self.parked, c);
            }
            if !kept {
                // (not an error: the window's arrival starts it all)
                self.term(current);
                return None;
            }
        }
        self.damage = d.damage();
        let yes = |b| if b { "yes" } else { "no" };
        logi(&format!("partial redraw (P14): buffer age {}, partial update {}, swap with damage {}", yes(self.damage.age), yes(self.damage.can_set()), yes(self.damage.can_swap())));
        match d.load_gl() {
            Ok(g) => gpu::gl::set_gl(g),
            Err(e) => return fail(&format!("OpenGL ES: {e}"), self),
        }
        // A new context holds none of what an old one did, whether or not the old one's
        // teardown has run yet.
        rdil_render::font::graphics_lost();
        gpu::lost();
        if !gpu::init() {
            loge("rdil's renderer could not start; the screen will be blank");
        }
        Some(())
    }

    /// A window again, for the context park() kept. False, with everything torn down, when
    /// the context did not survive the wait or the window takes no surface.
    fn resume(&mut self, w: &Window<'_>, current: bool) -> bool {
        let (Some(d), Some(c)) = (self.display, self.context) else { return false };
        self.surface = d.window_surface(w);
        if self.surface.is_none() || !d.make_current(self.surface, c) {
            logi(&format!("the GL context did not outlive the window (EGL error 0x{:x}); starting a new one", egl::error()));
            self.term(current);
            return false;
        }
        if let Some(p) = self.parked.take() {
            d.destroy_surface(p);
        }
        d.swap_interval(1);
        true
    }

    /// The window is going. Without a surfaceless context or a pbuffer everything goes, as
    /// for an instance a newer one has replaced, which keeps nothing.
    pub(crate) fn park(&mut self, current: bool) {
        let (Some(d), Some(c)) = (self.display, self.context) else { return self.term(current) };
        if !current {
            return self.term(current);
        }
        let mut kept = self.surfaceless && d.make_current(None, c);
        if !kept {
            // (The one it is parked on already, when there is one: parked twice running --
            // or prepared before a window that never came -- made a second and lost the
            // first.)
            if self.parked.is_none() {
                self.parked = d.pbuffer();
            }
            kept = self.parked.is_some() && d.make_current(self.parked, c);
        }
        if !kept {
            logi("the GL context cannot be kept without a window; it goes with it");
            return self.term(current);
        }
        if let Some(s) = self.surface.take() {
            d.destroy_surface(s);
        }
    }

    /// Everything of this instance's goes. The display is the process's: only the newest
    /// instance terminates it.
    pub(crate) fn term(&mut self, current: bool) {
        if self.context.is_some() {
            // every texture goes with the context: each uploads again when next drawn
            rdil_render::font::graphics_lost();
            gpu::lost();
        }
        let Some(d) = self.display.take() else { return };
        d.release_current();
        if let Some(c) = self.context.take() {
            d.destroy_context(c);
        }
        for s in [self.surface.take(), self.parked.take()].into_iter().flatten() {
            d.destroy_surface(s);
        }
        if current {
            d.terminate();
        }
    }

    pub(crate) fn size(&self) -> (i32, i32) {
        match (&self.display, self.surface) {
            (Some(d), Some(s)) => d.size(s),
            _ => (0, 0),
        }
    }

    pub(crate) fn buffer_age(&self) -> i32 {
        match (&self.display, self.surface) {
            (Some(d), Some(s)) if self.damage.age => d.buffer_age(s),
            _ => 0,
        }
    }

    /// Before anything is drawn: what the driver may leave as it was.
    pub(crate) fn set_damage(&self, r: egl::GlRect) {
        if let (Some(d), Some(s)) = (&self.display, self.surface) {
            d.set_damage(&self.damage, s, r);
        }
    }

    /// Shows the frame; `changed` is what it changed, None for all of it.
    pub(crate) fn swap(&self, changed: Option<egl::GlRect>) -> Swap {
        let (Some(d), Some(s)) = (&self.display, self.surface) else { return Swap::Shown };
        let shown = match changed {
            Some(r) => d.swap_with_damage(&self.damage, s, r),
            None => d.swap(s),
        };
        if shown {
            return Swap::Shown;
        }
        match egl::error() {
            egl::CONTEXT_LOST => Swap::Lost,
            why => Swap::Failed(why),
        }
    }
}
