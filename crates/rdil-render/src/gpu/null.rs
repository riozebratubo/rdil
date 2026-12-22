//! The null backend: no GPU, every texture's pixels kept in memory. What a build with no
//! backend feature gets -- the tests, and R4 before R5's backends -- and what a parity check
//! reads uploads back from (`texture_pixels()`).

use super::{Format, FrameStats};
use crate::draw::{DrawList, TextureId, note_texture};
use std::cell::RefCell;
use std::collections::HashMap;

struct Texture {
    w: i32,
    h: i32,
    fmt: Format,
    px: Vec<u8>,
    mipmapped: bool,
}

struct Backend {
    ready: bool,
    generation: i32,
    next: TextureId,
    textures: HashMap<TextureId, Texture>,
    stats: FrameStats,
}

thread_local! {
    static BE: RefCell<Backend> = RefCell::new(Backend { ready: false, generation: 0, next: 1, textures: HashMap::new(), stats: FrameStats::default() });
}

/// Starts the backend: true once it can make textures.
pub fn init() -> bool {
    BE.with(|b| {
        let mut b = b.borrow_mut();
        if !b.ready {
            b.ready = true;
            b.generation += 1;
        }
        true
    })
}

pub fn shutdown() {
    BE.with(|b| {
        let mut b = b.borrow_mut();
        b.ready = false;
        b.textures.clear();
    });
}

/// The context went away: every texture with it, and the next init() is a new generation.
pub fn lost() {
    BE.with(|b| {
        let mut b = b.borrow_mut();
        b.ready = false;
        b.textures.clear();
    });
}

/// Moves each time a context is made: what was uploaded to an older one is gone.
pub fn generation() -> i32 {
    BE.with(|b| b.borrow().generation)
}

pub fn ready() -> bool {
    BE.with(|b| b.borrow().ready)
}

/// A texture `w` x `h` of `fmt`, filled from `pixels` (or zero); 0 when it cannot be made.
pub fn create_texture(w: i32, h: i32, fmt: Format, pixels: Option<&[u8]>) -> TextureId {
    let id = BE.with(|b| {
        let mut b = b.borrow_mut();
        if !b.ready || w <= 0 || h <= 0 {
            return 0;
        }
        let n = w as usize * h as usize * fmt.bytes();
        let mut px = vec![0u8; n];
        if let Some(p) = pixels {
            let k = n.min(p.len());
            px[..k].copy_from_slice(&p[..k]);
        }
        let id = b.next;
        b.next += 1;
        b.textures.insert(id, Texture { w, h, fmt, px, mipmapped: false });
        id
    });
    if id != 0 {
        note_texture(id);
    }
    id
}

/// Rewrites the `w` x `h` rectangle at (x, y) of `tex` from `pixels` (rows `w` wide).
#[allow(clippy::too_many_arguments)]
pub fn update_texture(tex: TextureId, x: i32, y: i32, w: i32, h: i32, fmt: Format, pixels: &[u8]) {
    let done = BE.with(|b| {
        let mut b = b.borrow_mut();
        let Some(t) = b.textures.get_mut(&tex) else {
            return false;
        };
        if t.fmt != fmt || x < 0 || y < 0 || w <= 0 || h <= 0 || x + w > t.w || y + h > t.h {
            return false;
        }
        let bpp = fmt.bytes();
        for row in 0..h as usize {
            let src = row * w as usize * bpp;
            let dst = ((y as usize + row) * t.w as usize + x as usize) * bpp;
            let n = w as usize * bpp;
            if src + n <= pixels.len() {
                t.px[dst..dst + n].copy_from_slice(&pixels[src..src + n]);
            }
        }
        true
    });
    if done {
        note_texture(tex);
    }
}

pub fn destroy_texture(tex: TextureId) {
    BE.with(|b| {
        b.borrow_mut().textures.remove(&tex);
    });
}

pub fn make_mipmapped(tex: TextureId) -> bool {
    BE.with(|b| b.borrow_mut().textures.get_mut(&tex).map(|t| t.mipmapped = true).is_some())
}

/// Draws the list: nothing to draw on.
pub fn render(_dl: &DrawList, _fb_w: i32, _fb_h: i32) {
    crate::draw::run_before_render();
}

/// Draws the list into RGBA pixels: the null backend has none to give.
pub fn render_to_rgba(_dl: &DrawList, _w: i32, _h: i32, _rgba: &mut Vec<u8>) -> bool {
    crate::draw::run_before_render();
    false
}

pub fn last_stats() -> FrameStats {
    BE.with(|b| b.borrow().stats)
}

/// The null backend's own: every texture there is, in id order.
pub fn texture_ids() -> Vec<TextureId> {
    let mut ids: Vec<TextureId> = BE.with(|b| b.borrow().textures.keys().copied().collect());
    ids.sort_unstable();
    ids
}

/// The null backend's own: a texture's size, format and pixels as last uploaded.
pub fn texture_pixels(tex: TextureId) -> Option<(i32, i32, Format, Vec<u8>)> {
    BE.with(|b| b.borrow().textures.get(&tex).map(|t| (t.w, t.h, t.fmt, t.px.clone())))
}
