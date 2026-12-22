//! No GPU route (the Mac, or a build with no FFmpeg): every video decodes on the CPU.

use crate::ff::{File, GpuDevice};
use rdil_render::draw::TextureId;

pub fn note_renderer() {}

pub fn decoder_device() -> Option<GpuDevice> {
    None
}

/// Never made.
pub enum Picture {}

#[derive(Default)]
pub struct Convert;

impl Convert {
    pub fn picture(&mut self, _f: &mut File, _w: i32, _h: i32, _rotation: i32) -> Option<Picture> {
        None
    }
}

#[derive(Default)]
pub struct Show;

impl Show {
    pub fn lost(&mut self) {}

    pub fn show(&mut self, p: &Picture, _tex: TextureId) -> bool {
        match *p {}
    }
}
