//! The GPU's route on the Mac (DIL's dil_video_videotoolbox.mm, D92 stage 4): VideoToolbox
//! decoding, each picture a CVPixelBuffer whose planes become Metal textures through
//! CoreVideo's texture cache (no copy), drawn into the element's texture on the renderer's
//! own queue by a small shader that also does the colour conversion, the rotation and, for
//! HDR, the tone mapping (rdil-sys's metal_video.rs). Metal only: under OpenGL there is no
//! device here and videos decode on the CPU. Any step that fails makes the player fall back
//! to the CPU.

use crate::ff::{File, GpuDevice, TakenFrame};
use rdil_render::draw::TextureId;
use rdil_render::gpu;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

/// The frames are drawn with Metal, as last noted.
static METAL: AtomicBool = AtomicBool::new(false);

pub fn note_renderer() {
    METAL.store(gpu::metal_selected() && gpu::ready(), Ordering::Relaxed);
}

/// Decoding thread: the one device, opened the first time.
pub fn decoder_device() -> Option<GpuDevice> {
    static DEVICE: OnceLock<Option<std::sync::Mutex<GpuDevice>>> = OnceLock::new();
    if !METAL.load(Ordering::Relaxed) {
        return None;
    }
    let d = DEVICE.get_or_init(|| {
        let d = GpuDevice::videotoolbox();
        if d.is_none() {
            rdil_core::log::info("video", "no VideoToolbox: videos decode on the CPU");
        }
        d.map(std::sync::Mutex::new)
    });
    d.as_ref().map(|d| d.lock().unwrap_or_else(|e| e.into_inner()).clone())
}

/// A decoded picture, still VideoToolbox's buffer.
pub struct Picture {
    frame: TakenFrame,
    rotation: i32,
}

/// Nothing to keep: the frame thread draws.
#[derive(Default)]
pub struct Convert;

impl Convert {
    pub fn picture(&mut self, f: &mut File, _w: i32, _h: i32, rotation: i32) -> Option<Picture> {
        Some(Picture { frame: f.take()?, rotation })
    }
}

/// The shader's constants (metal_video.rs's Params): the turn, column by column, from the
/// target's position to the picture's; the matrix, the range, the transfer.
fn params(rotation: i32, matrix: i32, full: i32, transfer: i32) -> [u8; 32] {
    let turn: [f32; 4] = match rotation {
        90 => [0.0, -1.0, 1.0, 0.0],
        180 => [-1.0, 0.0, 0.0, -1.0],
        270 => [0.0, 1.0, -1.0, 0.0],
        _ => [1.0, 0.0, 0.0, 1.0],
    };
    let mut out = [0u8; 32];
    for (i, v) in turn.iter().enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(&v.to_ne_bytes());
    }
    for (i, v) in [matrix, full, transfer, 0].iter().enumerate() {
        out[16 + i * 4..20 + i * 4].copy_from_slice(&v.to_ne_bytes());
    }
    out
}

/// The frame thread's side, one an element: nothing of its own (the pipeline is the
/// renderer's).
#[derive(Default)]
pub struct Show;

impl Show {
    pub fn lost(&mut self) {}

    pub fn show(&mut self, p: &Picture, tex: TextureId) -> bool {
        let Some(b) = p.frame.pixel_buffer() else { return false };
        // SAFETY: the buffer is the taken frame's, alive while `p` is; the renderer retains
        // it for as long as the GPU reads it.
        unsafe { gpu::draw_pixel_buffer(tex, b.buffer, &params(p.rotation, b.matrix, b.full, b.transfer)) }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn params_are_the_shaders() {
        let p = super::params(90, 1, 0, 2);
        assert_eq!(f32::from_ne_bytes(p[4..8].try_into().unwrap()), -1.0);
        assert_eq!(i32::from_ne_bytes(p[16..20].try_into().unwrap()), 1);
        assert_eq!(i32::from_ne_bytes(p[24..28].try_into().unwrap()), 2);
    }
}
