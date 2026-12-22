//! The Video element (DIL's dil_video_item.h): a video file, playing in its box.
//!
//! ```text
//! Video {
//!     anchors.fill: parent
//!     source: path                // a file; empty shows nothing
//!     playing: true
//!     muted: true                 // the default, and always how a new source starts
//!     loops: true
//!     fillMode: Image.PreserveAspectFit
//! }
//! ```
//!
//! It paints nothing until its first frame is ready, so whatever is under it (a poster)
//! stays until then. To stop a video, empty its source: that lets go of the player, and
//! the same source set again starts from the beginning. `visible: false` is not a stop: a
//! hidden item is not ticked, so its player and sound stay as they were.

use crate::player::Frame;
use crate::{Shared, acquire, give_back, loaded_now, set_active};
use rdil_render::draw::{DrawList, Vec2};
use rdil_render::draw::TextureId;
use rdil_render::gpu::{self, Format};
use rdil_ui::FillMode;
use rdil_ui::custom::CustomItem;
use rdil_ui::values::{Constraints, Ctx, Rect, Size};
use std::any::Any;

/// What turns frames into the texture the element draws (DIL's Presenter). Frame
/// thread.
#[derive(Default)]
pub struct Presenter {
    tex: TextureId,
    w: i32,
    h: i32,
    /// `tex` is one the GPU's pictures are drawn into, not one pixels are uploaded to
    target: bool,
    show: crate::gpu::Show,
    /// the GPU generation `tex` belongs to; -1 none yet
    gen_: i32,
}

impl Presenter {
    pub fn new() -> Presenter {
        let mut p = Presenter::default();
        p.gen_ = -1;
        p
    }

    /// The texture the pictures are in; 0 before the first.
    pub fn texture(&self) -> TextureId {
        self.tex
    }

    /// Puts `f` in the texture. False when it could not: for one of the GPU's, the player
    /// should go on with the CPU.
    pub fn present(&mut self, f: &Frame) -> bool {
        let (rgba, w, h) = (&f.rgba, f.w, f.h);
        if self.gen_ != gpu::generation() {
            self.show.lost();
            self.tex = 0;
            self.w = 0;
            self.h = 0;
            self.gen_ = gpu::generation();
        }
        if rgba.is_empty() && f.gpu.is_none() {
            return false;
        }
        let same = self.tex != 0 && self.w == w && self.h == h && self.target == f.gpu.is_some();
        if !same {
            if self.tex != 0 {
                gpu::destroy_texture(self.tex);
            }
            self.target = f.gpu.is_some();
            self.tex = if self.target { gpu::create_target_texture(w, h) } else { gpu::create_texture(w, h, Format::Rgba8, Some(rgba)) };
            self.w = w;
            self.h = h;
        }
        if let Some(picture) = &f.gpu {
            return self.tex != 0 && self.show.show(picture, self.tex);
        }
        if !same {
            return self.tex != 0;
        }
        gpu::update_texture(self.tex, 0, 0, w, h, Format::Rgba8, rgba);
        true
    }
}

impl Drop for Presenter {
    fn drop(&mut self) {
        if self.tex != 0 && self.gen_ == gpu::generation() {
            gpu::destroy_texture(self.tex);
        }
    }
}

pub struct VideoItem {
    pub source: String,
    pub playing: bool,
    pub muted: bool,
    pub loops: bool,
    pub fill_mode: FillMode,
    opened: String,
    player: Option<Shared>,
    presenter: Option<Presenter>,
    serial: u64,
    /// a new frame to present in paint()
    fresh: bool,
}

impl Default for VideoItem {
    fn default() -> VideoItem {
        VideoItem::new()
    }
}

impl VideoItem {
    pub fn new() -> VideoItem {
        VideoItem { source: String::new(), playing: true, muted: true, loops: true, fill_mode: FillMode::PreserveAspectFit, opened: String::new(), player: None, presenter: None, serial: 0, fresh: false }
    }

    fn release(&mut self) {
        if let Some(p) = self.player.take() {
            give_back(p);
            // what was painted is gone
            self.serial += 1;
        }
        self.presenter = None;
        self.fresh = false;
    }

    /// The picture's rectangle in `frame`, by fillMode.
    fn fitted(&self, frame: Rect) -> Rect {
        let (w, h) = self.player.as_ref().map_or((0, 0), |p| p.borrow().display_size());
        if matches!(self.fill_mode, FillMode::Stretch) || w <= 0 || h <= 0 || frame.w <= 0.0 || frame.h <= 0.0 {
            return frame;
        }
        let s = (frame.w / w as f32).min(frame.h / h as f32);
        let (bw, bh) = (w as f32 * s, h as f32 * s);
        Rect { x: frame.x + (frame.w - bw) * 0.5, y: frame.y + (frame.h - bh) * 0.5, w: bw, h: bh }
    }

    /// The player, for an app's Rust that wants more than the active_* calls (tests).
    pub fn player(&self) -> Option<std::cell::Ref<'_, crate::Player>> {
        self.player.as_ref().map(|p| p.borrow())
    }

    /// Whether a frame has been put up (tests).
    pub fn shown_serial(&self) -> u64 {
        self.serial
    }
}

impl Drop for VideoItem {
    fn drop(&mut self) {
        self.release();
    }
}

impl CustomItem for VideoItem {
    fn measure(&mut self, _c: &Ctx, _con: Constraints) -> Size {
        Size::default()
    }

    fn tick(&mut self, c: &Ctx, frame: Rect) -> Option<f64> {
        if self.source != self.opened {
            self.release();
            self.opened = self.source.clone();
        }
        if self.source.is_empty() {
            return None;
        }
        if self.player.is_none() {
            // (a player opened before the renderer's device is there would stay on the CPU)
            if !loaded_now() || gpu::device_pending() {
                return Some(c.time + 0.03);
            }
            self.player = Some(acquire(&self.source));
            self.presenter = Some(Presenter::new());
        }
        let r = self.fitted(frame);
        let p = self.player.clone()?;
        let (fresh, due, failed, lost) = {
            let mut pl = p.borrow_mut();
            pl.set_target((r.w + 0.5) as i32, (r.h + 0.5) as i32);
            pl.set_loop(self.loops);
            pl.set_muted(self.muted);
            pl.set_playing(self.playing, c.time);
            let (fresh, due) = pl.update(c.time);
            let lost = self.presenter.as_ref().is_some_and(|s| s.gen_ != -1 && s.gen_ != gpu::generation()) && pl.current().is_some();
            (fresh, due, pl.failed().is_some(), lost)
        };
        if fresh {
            self.serial += 1;
            self.fresh = true;
            set_active(&p);
        } else if lost {
            // The picture went with the GPU's context: the frame held is put up again. A
            // new serial, since a recording of this paint names the texture that is gone.
            self.serial += 1;
            self.fresh = true;
        }
        if due >= 1e8 || failed {
            // paused with its picture up, or never to play
            return None;
        }
        // the decoder has not got there yet: soon
        Some(if due >= 0.0 { c.time + due } else { c.time + 0.008 })
    }

    fn paint(&mut self, _c: &Ctx, dl: &mut DrawList, frame: Rect) {
        let Some(p) = self.player.clone() else { return };
        let r = self.fitted(frame);
        let Some(pr) = self.presenter.as_mut() else { return };
        if self.fresh {
            self.fresh = false;
            let mut pl = p.borrow_mut();
            let failed = pl.current().is_some_and(|f| !pr.present(f) && f.gpu.is_some());
            if failed {
                pl.fall_back_to_cpu();
            }
            pl.first_presented();
        }
        if pr.tex != 0 && pr.gen_ == gpu::generation() {
            dl.add_image(pr.tex, Vec2::new(r.x, r.y), Vec2::new(r.x + r.w, r.y + r.h), Vec2::new(0.0, 0.0), Vec2::new(1.0, 1.0), 0xFFFF_FFFF);
        }
    }

    fn paint_sig(&self) -> Option<u64> {
        Some(self.serial.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0x5649_4445)
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}
