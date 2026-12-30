// (a target with no operating system: the standard library is there, with a platform that
// does nothing behind it, and has to be asked for by name)
#![cfg_attr(target_os = "none", feature(restricted_std))]
//! rdil on a device with a panel and no window system (DIL's dil/embedded/dil_embedded.h
//! and dil/app/dil_app_embedded.cpp).
//!
//! A phone and a desktop each have a host of their own, written around what their system
//! gives them. A Linux board that draws straight into its framebuffer and a microcontroller
//! with a panel on a bus give next to nothing, and the same next to nothing: somewhere to
//! put pixels, a touch panel or a few keys, and a clock. So they share one host -- the
//! frame loop, drawn on demand, by the software renderer (rdil-render's `soft`) -- over a
//! [`Board`], which is all a new device has to write.
//!
//! A display is one of two kinds, and the host draws each its own way:
//!
//! - **with a framebuffer**: [`Board::framebuffer`] hands the whole frame's pixels, kept
//!   by the board. The host draws what changed into them and says which part that was
//!   ([`Board::frame_end`]). [`Display::buffer_age`] tells it what the buffer holds: 1 for
//!   the frame before, 2 where two are flipped, 0 for nothing that can be relied on.
//! - **without**: [`Display::band_rows`] says how much the host may hold at a time. It
//!   draws the rows that changed a band at a time into a buffer of its own -- that many
//!   rows of the width that changed -- and hands each to [`Board::flush`].
//!
//! Both draw only what changed since the last frame, and both come to the same pixels.
//!
//! [`MemoryBoard`] is a board with no hardware at all: the panel's memory kept here, its
//! events and its clock scripted. What the host's own tests run on, and what an app's can.
//!
//! One thread. Everything here is called from the loop.

#[cfg(target_os = "linux")]
mod linuxfb;
mod keymap;
mod keymap_tables;
mod memory;

#[cfg(target_os = "linux")]
pub use linuxfb::LinuxFb;

pub use keymap::{KeyTyper, Keymap};
pub use memory::MemoryBoard;
pub use rdil_render::gpu::soft::PixelFormat;

use rdil_core::pacing::FrameSchedule;
use rdil_render::draw::{ClipRect, DamageTracker, DrawList, set_draw_shared};
use rdil_render::gpu::{self, soft};
use rdil_ui::{Component, Ctx, Cx, Rect};

/// What a board's panel is.
#[derive(Clone, Copy, Debug)]
pub struct Display {
    /// pixels
    pub width: i32,
    pub height: i32,
    /// How big a pixel is: 160 makes a dp one pixel. Most small panels are drawn at 160
    /// whatever they measure, so a 48 dp button is 48 pixels.
    pub dpi: i32,
    pub format: PixelFormat,
    /// How often the panel can show a frame: an animation is drawn no faster.
    pub refresh_hz: i32,
    /// With a framebuffer: what it holds before a frame (see the module's note).
    pub buffer_age: i32,
    /// With no framebuffer: rows a band.
    pub band_rows: i32,
    /// How many bytes the layers of a frame may take; 0 for no limit.
    pub layer_budget: usize,
    /// A panel mounted turned: how far the picture is turned clockwise on it, 0, 90, 180
    /// or 270. `width` and `height` stay the panel's own; the app is laid out in the
    /// turned size, and the host turns what it draws on its way into the framebuffer and
    /// the pointer's events back. Only where there is a framebuffer: a panel on a bus is
    /// turned by its own controller.
    pub rotation: i32,
}

impl Default for Display {
    fn default() -> Display {
        Display { width: 0, height: 0, dpi: 160, format: PixelFormat::Rgb565, refresh_hz: 60, buffer_age: 1, band_rows: 16, layer_budget: 0, rotation: 0 }
    }
}

/// What the board saw. A touch panel sends Down, Move and Up with the finger's `id`; keys
/// are rdil-core's key codes.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    Down { id: i32, x: f32, y: f32 },
    Move { id: i32, x: f32, y: f32 },
    Up { id: i32, x: f32, y: f32 },
    Key { down: bool, code: i32, mods: i32, text: String, repeat: bool },
    /// A mouse: where its arrow is now, its left button, its wheel (notches, away from the
    /// user positive). The host draws the arrow where the display is a framebuffer.
    MouseMove { x: f32, y: f32 },
    MouseDown { x: f32, y: f32 },
    MouseUp { x: f32, y: f32 },
    Wheel { x: f32, y: f32, delta: f32 },
    /// the app is to end
    Quit,
}

/// All a device has to write.
pub trait Board {
    /// The panel brought up. None: there is none, and the app ends.
    fn begin(&mut self) -> Option<Display>;

    /// Before a frame is drawn: the buffer it goes into and its age, where they change
    /// from frame to frame (two buffers flipped). False: no frame now.
    fn frame_begin(&mut self, _d: &mut Display) -> bool {
        true
    }

    /// The whole frame's pixels and the bytes from one row to the next, for a board that
    /// keeps a framebuffer; None for one that takes bands.
    fn framebuffer(&mut self) -> Option<(&mut [u8], usize)> {
        None
    }

    /// With no framebuffer: w x h pixels in the display's format, their top-left at
    /// (x, y), rows `w` pixels apart, to the panel. The bands of a frame come top to
    /// bottom, all with the same x and w.
    fn flush(&mut self, _x: i32, _y: i32, _w: i32, _h: i32, _pixels: &[u8]) {}

    /// The frame is drawn: show it. (x, y, w, h) is what changed; w is 0 for a frame that
    /// changed nothing, which is then not shown.
    fn frame_end(&mut self, _x: i32, _y: i32, _w: i32, _h: i32) {}

    /// The next thing that happened, or None when nothing has.
    fn poll(&mut self) -> Option<Event>;

    /// Seconds, from anywhere, never going back.
    fn now(&mut self) -> f64;

    /// Nothing to do for `seconds` (None: for as long as nothing happens): sleep until
    /// then or until poll() would have something. Returning early is always right.
    fn wait(&mut self, seconds: Option<f64>);

    /// The app is ending.
    fn end(&mut self) {}
}

static FONTS: std::sync::Mutex<Vec<(String, i32, &'static [u8])>> = std::sync::Mutex::new(Vec::new());

/// A face of the app's own text, carried in the program: there are no system fonts to look
/// for. Before [`Host::new`]; the first of weight 400 is what text is in unless it says.
pub fn add_font(name: &str, weight: i32, data: &'static [u8]) {
    if let Ok(mut f) = FONTS.lock() {
        f.push((name.to_string(), weight, data));
    }
}

static GLYPHS: std::sync::Mutex<Option<&'static [u8]>> = std::sync::Mutex::new(None);

/// The app's glyphs made ahead of time (rdil_render::font::adopt_baked): what a run of the
/// app somewhere with memory to spare wrote with `font::write_baked`. Before [`Host::new`].
/// The device then draws them from the program's own bytes: the atlas page costs no memory
/// and its glyphs no time. `None` takes it back, for the run that makes them again.
pub fn add_glyphs(data: Option<&'static [u8]>) {
    if let Ok(mut g) = GLYPHS.lock() {
        *g = data;
    }
}

/// The faces [`add_font`] was given, loaded and registered as the one family.
fn load_fonts(scale: f32) {
    use rdil_render::font;
    let fonts = FONTS.lock().map(|f| f.clone()).unwrap_or_default();
    let mut regular = None;
    for (name, weight, data) in fonts {
        let f = font::load_named_static(&name, data);
        if f.is_none() {
            rdil_core::log::error("rdil", &format!("font {name} could not be read"));
            continue;
        }
        font::register_face("sans-serif", weight, false, f);
        if weight == 400 && regular.is_none() {
            regular = Some(f);
        }
    }
    match regular {
        Some(f) => {
            font::set_default_family("sans-serif");
            font::set_default(f, 16.0 * scale);
        }
        None => rdil_core::log::error("rdil", "no font: text draws as nothing (rdil_host_embedded::add_font)"),
    }
    // glyphs made ahead of time, drawn from where the program carries them
    if let Some(baked) = GLYPHS.lock().ok().and_then(|g| *g) {
        font::adopt_baked(baked);
    }
}

/// The app on a board: its screen, its context, and the loop.
pub struct Host<T: Component, B: Board> {
    pub board: B,
    pub display: Display,
    pub cx: Cx,
    pub screen: T,
    dl: DrawList,
    sched: FrameSchedule,
    damage: DamageTracker,
    last: f64,
    band: Vec<u8>,
    /// The mouse: whether its button holds, where its arrow is (None until a mouse is heard
    /// from), and where the arrow was drawn in the last two frames -- a display that flips
    /// two buffers shows the one before last, with the arrow where it was then.
    mouse_held: bool,
    cursor: Option<(f32, f32)>,
    cursor_was: [ClipRect; 2],
    cursor_list: DrawList,
    /// quarter turns clockwise (Display::rotation, where there is a framebuffer)
    turn: i32,
    quit: bool,
    /// frames built, and of those the ones that changed something on the panel
    pub frames: u64,
    pub shown: u64,
}

impl<T: Component, B: Board> Host<T, B> {
    /// The panel brought up and the screen built. None when the board has no display.
    /// The app's fonts are its own to register before this (rdil_render::font).
    pub fn new(board: B) -> Option<Host<T, B>> {
        Host::new_with(board, |_| {})
    }

    /// The same, with what the app's files do as the program starts run first: the
    /// `dil_init_modules` rdilc writes beside the app's components.
    pub fn new_with(mut board: B, init: impl FnOnce(&mut Cx)) -> Option<Host<T, B>> {
        let display = board.begin()?;
        if display.width <= 0 || display.height <= 0 {
            rdil_core::log::error("rdil", "the board has no display");
            return None;
        }
        let turn = if board.framebuffer().is_some() { display.rotation.rem_euclid(360) / 90 } else { 0 };
        gpu::init();
        soft::set_layer_budget(display.layer_budget);
        load_fonts(display.dpi as f32 / 160.0);
        // the board's clock is the app's: nothing here asks the system for the time
        let mut cx = Cx::manual();
        cx.set_now(board.now() * 1000.0);
        cx.set_scale(display.dpi as f32 / 160.0);
        init(&mut cx);
        let screen = T::new_root(&mut cx);
        let mut sched = FrameSchedule::new();
        sched.dirty = true;
        Some(Host { board, display, cx, screen, dl: DrawList::new(), sched, damage: DamageTracker::default(), last: 0.0, band: Vec::new(), mouse_held: false, cursor: None, cursor_was: [ClipRect::default(); 2], cursor_list: DrawList::new(), turn, quit: false, frames: 0, shown: 0 })
    }

    /// Runs until the board says to end. The process's exit code.
    pub fn run(mut self) -> i32 {
        while self.step() {}
        self.screen.destroy(&mut self.cx);
        self.board.end();
        0
    }

    /// The size the app is laid out in: the panel's, turned.
    pub fn size(&self) -> (i32, i32) {
        if self.turn & 1 == 1 { (self.display.height, self.display.width) } else { (self.display.width, self.display.height) }
    }

    /// A point of the panel as the app sees it.
    fn to_app(&self, x: f32, y: f32) -> (f32, f32) {
        let (w, h) = (self.display.width as f32, self.display.height as f32);
        match self.turn {
            1 => (y, w - x),
            2 => (w - x, h - y),
            3 => (h - y, x),
            _ => (x, y),
        }
    }

    /// One turn of the loop: what happened taken, then a frame if one is due, or a wait
    /// until one is. False once the app is to end.
    pub fn step(&mut self) -> bool {
        let now = self.board.now();
        self.cx.set_now(now * 1000.0);
        while let Some(e) = self.board.poll() {
            self.sched.dirty = true;
            match e {
                Event::Down { id, x, y } => {
                    let (x, y) = self.to_app(x, y);
                    self.cx.tree.press(id, x, y, now);
                }
                Event::Move { id, x, y } => {
                    let (x, y) = self.to_app(x, y);
                    self.cx.tree.pointer_move(id, x, y, now);
                }
                Event::Up { id, x, y } => {
                    let (x, y) = self.to_app(x, y);
                    self.cx.tree.release(id, x, y, now);
                }
                Event::MouseMove { x, y } => {
                    let (x, y) = self.to_app(x, y);
                    self.cursor = Some((x, y));
                    if self.mouse_held {
                        self.cx.tree.pointer_move(0, x, y, now);
                    } else {
                        self.cx.tree.hover(x, y, now);
                    }
                }
                Event::MouseDown { x, y } => {
                    let (x, y) = self.to_app(x, y);
                    self.mouse_held = true;
                    self.cx.tree.press(0, x, y, now);
                }
                Event::MouseUp { x, y } => {
                    let (x, y) = self.to_app(x, y);
                    self.mouse_held = false;
                    self.cx.tree.release(0, x, y, now);
                }
                Event::Wheel { x, y, delta } => {
                    let (x, y) = self.to_app(x, y);
                    self.cx.tree.wheel(x, y, 0.0, delta, now);
                }
                Event::Key { down, code, mods, text, repeat } => {
                    self.cx.tree.key(down, code, mods, &text, repeat);
                }
                Event::Quit => self.quit = true,
            }
        }
        self.sched.asked_between_frames(self.cx.frame_wanted_in(), now);
        if self.quit {
            return false;
        }
        // no sooner than the panel can show another: with no vsync to wait on, an
        // animation would otherwise be built as fast as the CPU goes
        let period = 1.0 / self.display.refresh_hz.max(1) as f64;
        let earliest = self.last + period;
        if self.sched.due(now) {
            if now >= earliest {
                self.draw_frame(now);
            } else {
                self.board.wait(Some(earliest - now));
            }
        } else {
            self.board.wait(self.sched.sleep_seconds(now));
        }
        true
    }

    fn draw_frame(&mut self, now: f64) {
        self.sched.dirty = false;
        if !self.board.frame_begin(&mut self.display) {
            // nowhere to draw now: the tasks still run, and whatever next asks for a frame
            // finds out whether there is
            self.cx.begin_frame_time();
            rdil_core::frame::run_frame_tasks(&mut self.cx);
            self.sched.take_idle(self.cx.frame_wanted_in(), now, 1.0 / 30.0);
            return;
        }
        let dt = if self.last > 0.0 { ((now - self.last) as f32).clamp(0.0, 0.1) } else { 1.0 / 60.0 };
        self.last = now;
        self.frames += 1;

        self.cx.begin_frame_time();
        rdil_core::frame::run_frame_tasks(&mut self.cx);
        let (w, h) = self.size();
        let scale = self.display.dpi as f32 / 160.0;
        let whole = Rect::new(0.0, 0.0, w as f32, h as f32);
        let c = Ctx { scale, dt, bounds: whole, px: 1.0, time: now, session: Default::default() };
        self.cx.set_scale(scale);
        let mut dl = std::mem::take(&mut self.dl);
        self.cx.begin_drawn_frame(scale, whole, &mut dl);
        self.screen.build(&mut self.cx, &c, &mut dl);
        self.cx.end_drawn_frame(now, &dl);
        self.sched.take(self.cx.frame_wanted_in(), false, now);

        let bg = rdil_ui::screen::window_look(&self.cx).window;
        self.show(&dl, bg);
        self.dl = dl;
    }

    /// The usual arrow, black with a white edge, as a list of its own over what was just
    /// drawn into the framebuffer.
    fn draw_arrow(&mut self, x: f32, y: f32, at: ClipRect) {
        use rdil_render::draw::Vec2;
        use rdil_render::path::{FillRule, Join, Path, StrokeStyle, fill_path, stroke_path};
        let (w, h) = self.size();
        let p = [(0.0, 0.0), (0.0, 16.0), (4.0, 12.5), (7.0, 18.5), (9.5, 17.2), (6.5, 11.5), (11.5, 11.5)];
        let mut outline = Path::new();
        outline.move_to(Vec2::new(x + p[0].0, y + p[0].1));
        for q in &p[1..] {
            outline.line_to(Vec2::new(x + q.0, y + q.1));
        }
        outline.close();
        let mut list = std::mem::take(&mut self.cursor_list);
        list.begin(ClipRect::new(0.0, 0.0, w as f32, h as f32));
        fill_path(&mut list, &outline, 0xFF00_0000, FillRule::Winding);
        stroke_path(&mut list, &outline, 0xFFFF_FFFF, &StrokeStyle { width: 1.2, join: Join::Miter, ..StrokeStyle::default() });
        let format = self.display.format;
        let bpp = format.bytes();
        let turn = self.turn;
        let (pw, ph) = (self.display.width, self.display.height);
        if turn == 0 {
            if let Some((pixels, stride)) = self.board.framebuffer() {
                let mut t = soft::Target { pixels, width: w, height: h, stride, format, y0: 0, x0: 0 };
                soft::draw(&list, w, h, &mut t);
            }
        } else {
            // on a turned panel: the few pixels under the arrow turned back out of the
            // framebuffer, the arrow drawn over them, and in again
            let (ax0, ay0) = ((at.x0 as i32).max(0), (at.y0 as i32).max(0));
            let (ax1, ay1) = ((at.x1 as i32).min(w), (at.y1 as i32).min(h));
            if ax1 > ax0 && ay1 > ay0 {
                let (bw, bh) = ((ax1 - ax0) as usize, (ay1 - ay0) as usize);
                let mut under = vec![0u8; bw * bh * bpp];
                let place = |lx: i32, ly: i32| match turn {
                    1 => (pw - 1 - ly, lx),
                    2 => (pw - 1 - lx, ph - 1 - ly),
                    _ => (ly, ph - 1 - lx),
                };
                for pass in 0..2 {
                    if pass == 1 {
                        let mut t = soft::Target { pixels: &mut under, width: bw as i32, height: bh as i32, stride: bw * bpp, format, y0: ay0, x0: ax0 };
                        soft::draw(&list, w, h, &mut t);
                    }
                    let Some((fb, stride)) = self.board.framebuffer() else { break };
                    for r in 0..bh {
                        for c in 0..bw {
                            let (px, py) = place(ax0 + c as i32, ay0 + r as i32);
                            let f = py as usize * stride + px as usize * bpp;
                            let u = (r * bw + c) * bpp;
                            if pass == 0 {
                                under[u..u + bpp].copy_from_slice(&fb[f..f + bpp]);
                            } else {
                                fb[f..f + bpp].copy_from_slice(&under[u..u + bpp]);
                            }
                        }
                    }
                }
            }
        }
        self.cursor_list = list;
    }

    /// The frame just built, onto the panel: only what changed.
    fn show(&mut self, dl: &DrawList, bg: u32) {
        let (w, h) = self.size();
        let (mut changed, mut full) = self.damage.frame(dl, w, h, bg);
        // a buffer that holds an older frame than the last is missing what changed in
        // between as well; one that holds nothing known, everything
        let has_fb = self.board.framebuffer().is_some();
        if has_fb && self.display.buffer_age != 1 {
            let (c, older) = self.damage.for_age(self.display.buffer_age);
            changed = c;
            full = full || older;
        }
        if full {
            changed = ClipRect::new(0.0, 0.0, w as f32, h as f32);
        }
        // The arrow is drawn over the frame, in a framebuffer: where it was has to be drawn
        // again, and where it is now is part of what changed.
        let arrow = self.cursor.filter(|_| has_fb).map(|(x, y)| (x.floor(), y.floor()));
        let mut arrow_at = ClipRect::default();
        if let Some((x, y)) = arrow {
            arrow_at = ClipRect::new(x - 1.0, y - 1.0, x + 14.0, y + 20.0);
            for r in [arrow_at, self.cursor_was[0], self.cursor_was[1]] {
                if r.empty() {
                    continue;
                }
                changed = if changed.empty() { r } else { ClipRect::new(changed.x0.min(r.x0), changed.y0.min(r.y0), changed.x1.max(r.x1), changed.y1.max(r.y1)) };
            }
            self.cursor_was[1] = self.cursor_was[0];
            self.cursor_was[0] = arrow_at;
        }
        if changed.empty() {
            self.damage.not_shown();
            self.board.frame_end(0, 0, 0, 0);
            return;
        }
        let x0 = (changed.x0.floor() as i32).max(0);
        let y0 = (changed.y0.floor() as i32).max(0);
        let x1 = (changed.x1.ceil() as i32).min(w);
        let y1 = (changed.y1.ceil() as i32).min(h);
        set_draw_shared(|d| {
            d.partial = true;
            d.partial_clear = true;
            d.damage = ClipRect::new(x0 as f32, y0 as f32, x1 as f32, y1 as f32);
            d.clear = [(bg & 0xFF) as f32 / 255.0, ((bg >> 8) & 0xFF) as f32 / 255.0, ((bg >> 16) & 0xFF) as f32 / 255.0, 1.0];
        });
        let format = self.display.format;
        let bpp = format.bytes();
        soft::frame_begin(dl, w, h);
        let turn = self.turn;
        let (pw, ph) = (self.display.width, self.display.height);
        if turn == 0
            && let Some((pixels, stride)) = self.board.framebuffer()
        {
            let mut t = soft::Target { pixels, width: w, height: h, stride, format, y0: 0, x0: 0 };
            soft::draw_band(dl, &mut t);
        } else {
            // a band at a time, as wide as what changed and no wider: to the board, or
            // turned into a turned panel's framebuffer
            let bw = x1 - x0;
            let rows = if has_fb { 16 } else { self.display.band_rows.max(1) };
            let need = w as usize * rows as usize * bpp;
            if self.band.len() < need {
                self.band.resize(need, 0);
            }
            let stride = bw as usize * bpp;
            let mut y = y0;
            while y < y1 {
                let n = rows.min(y1 - y);
                let used = stride * n as usize;
                {
                    let mut t = soft::Target { pixels: &mut self.band[..used], width: bw, height: n, stride, format, y0: y, x0 };
                    soft::draw_band(dl, &mut t);
                }
                if let Some((fb, fb_stride)) = self.board.framebuffer() {
                    for r in 0..n {
                        let ly = y + r;
                        for c in 0..bw {
                            let lx = x0 + c;
                            let (px, py) = match turn {
                                1 => (pw - 1 - ly, lx),
                                2 => (pw - 1 - lx, ph - 1 - ly),
                                _ => (ly, ph - 1 - lx),
                            };
                            let from = (r as usize * bw as usize + c as usize) * bpp;
                            let to = py as usize * fb_stride + px as usize * bpp;
                            fb[to..to + bpp].copy_from_slice(&self.band[from..from + bpp]);
                        }
                    }
                } else {
                    self.board.flush(x0, y, bw, n, &self.band[..used]);
                }
                y += n;
            }
        }
        soft::frame_end();
        set_draw_shared(|d| d.partial = false);
        if let Some((x, y)) = arrow {
            self.draw_arrow(x, y, arrow_at);
        }
        self.shown += 1;
        // (what changed, as the panel has it)
        let (cw, ch) = (x1 - x0, y1 - y0);
        match turn {
            1 => self.board.frame_end(pw - y1, x0, ch, cw),
            2 => self.board.frame_end(pw - x1, ph - y1, cw, ch),
            3 => self.board.frame_end(y0, ph - x1, ch, cw),
            _ => self.board.frame_end(x0, y0, cw, ch),
        }
    }
}
