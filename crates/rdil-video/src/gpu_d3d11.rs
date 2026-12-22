//! The GPU's route on Windows (DIL's dil_video_d3d11.cpp): D3D11VA on a device of the
//! decoders' own beside the renderer's. The decoding thread converts each picture into a
//! texture both devices reach ([`Convert`]); the frame thread only copies that, on the GPU
//! ([`Show`]). The calls are rdil-sys's d3d11/video.

use crate::ff::{File, GpuDevice};
use rdil_render::draw::TextureId;
use rdil_render::gpu;
use rdil_sys::d3d11::Rect;
use rdil_sys::d3d11::video::{self as dv, AnyThreadDevice, Converter, Opened, SharedTexture, Surface};
use std::sync::{Arc, Mutex, MutexGuard};

/// Textures no picture holds, kept for the next.
const POOL_MAX: usize = 8;
/// Textures opened on the renderer's device, kept for when they come round again.
const OPENED_MAX: usize = 16;

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// The renderer's device, as last noted, and the decoders' made beside it.
struct Devices {
    renderer: Option<AnyThreadDevice>,
    /// None inside: made, and it could not be
    decoders: Option<Option<GpuDevice>>,
}

static DEVICES: Mutex<Devices> = Mutex::new(Devices { renderer: None, decoders: None });

/// Frame thread: which device the pictures will be shown on.
pub fn note_renderer() {
    let now = gpu::d3d11_device().map(|d| d.for_any_thread());
    let mut d = lock(&DEVICES);
    let same = match (&d.renderer, &now) {
        (Some(a), Some(b)) => a.same(b),
        (None, None) => true,
        _ => false,
    };
    if !same {
        // a new one (a lost device made again): the next decoder makes a device beside it
        *d = Devices { renderer: now, decoders: None };
    }
}

/// Decoding thread: the decoders' device, made the first time (tens of milliseconds).
pub fn decoder_device() -> Option<GpuDevice> {
    let mut d = lock(&DEVICES);
    let Devices { renderer, decoders } = &mut *d;
    let renderer = renderer.as_ref()?;
    decoders
        .get_or_insert_with(|| match renderer.decoder_device() {
            Ok(dev) => GpuDevice::d3d11(dev),
            Err(hr) => {
                rdil_core::log::warning("video", &format!("no device for the decoders (0x{:08x}): videos decode on the CPU", hr as u32));
                None
            }
        })
        .clone()
}

type Pool = Arc<Mutex<Vec<SharedTexture>>>;

/// One converted picture: its texture goes back for another when the last holder lets go.
pub struct Picture {
    tex: Option<SharedTexture>,
    pool: Pool,
}

impl Drop for Picture {
    fn drop(&mut self) {
        let mut free = lock(&self.pool);
        if let Some(t) = self.tex.take()
            && free.len() < POOL_MAX
        {
            free.push(t);
        }
    }
}

/// The decoding thread's side, one a player.
#[derive(Default)]
pub struct Convert {
    conv: Option<Converter>,
    pool: Pool,
}

/// DXGI's word for a picture's colours.
fn colours(matrix: i32, full: bool, transfer: i32) -> u32 {
    match (transfer, matrix, full) {
        (1, ..) => dv::DXGI_COLOR_SPACE_YCBCR_STUDIO_G2084_LEFT_P2020,
        (2, ..) => dv::DXGI_COLOR_SPACE_YCBCR_STUDIO_GHLG_TOPLEFT_P2020,
        (_, 2, true) => dv::DXGI_COLOR_SPACE_YCBCR_FULL_G22_LEFT_P2020,
        (_, 2, false) => dv::DXGI_COLOR_SPACE_YCBCR_STUDIO_G22_LEFT_P2020,
        (_, 1, true) => dv::DXGI_COLOR_SPACE_YCBCR_FULL_G22_LEFT_P709,
        (_, 1, false) => dv::DXGI_COLOR_SPACE_YCBCR_STUDIO_G22_LEFT_P709,
        (_, _, true) => dv::DXGI_COLOR_SPACE_YCBCR_FULL_G22_LEFT_P601,
        (_, _, false) => dv::DXGI_COLOR_SPACE_YCBCR_STUDIO_G22_LEFT_P601,
    }
}

impl Convert {
    /// The picture `f` received, upright at `w` x `h`. None when the GPU cannot.
    pub fn picture(&mut self, f: &mut File, w: i32, h: i32, rotation: i32) -> Option<Picture> {
        let s = f.surface()?;
        if self.conv.is_none() {
            // SAFETY: the device and context FFmpeg decodes with, live while the file is.
            self.conv = unsafe { Converter::new(s.device, s.context) }.ok();
        }
        let conv = self.conv.as_mut()?;
        let src = Surface { texture: s.texture, slice: s.slice, picture: Rect { left: s.left, top: s.top, right: s.right, bottom: s.bottom }, colours: colours(s.matrix, s.full != 0, s.transfer), rotation };
        let (w, h) = (u32::try_from(w).ok()?, u32::try_from(h).ok()?);
        let pool = &self.pool;
        // SAFETY: `s` names a texture of the converter's device, its slice held by the frame
        // the file keeps until the next receive, which `f`'s borrow rules out; FFmpeg's lock
        // is held around it.
        let made = s.locked(|| unsafe { conv.convert(&src, w, h, || lock(pool).pop()) });
        match made {
            Ok(tex) => Some(Picture { tex: Some(tex), pool: self.pool.clone() }),
            Err(hr) => {
                rdil_core::log::warning("video", &format!("the video processor failed (0x{:08x})", hr as u32));
                None
            }
        }
    }
}

/// The frame thread's side, one an element: the shared textures it has opened, by serial.
#[derive(Default)]
pub struct Show {
    opened: Vec<(u64, Opened)>,
}

impl Show {
    /// Forgets what was opened: the renderer's device is another now.
    pub fn lost(&mut self) {
        self.opened.clear();
    }

    /// `p` into `tex`, a target texture of its size.
    pub fn show(&mut self, p: &Picture, tex: TextureId) -> bool {
        let Some(shared) = &p.tex else { return false };
        gpu::draw_into_d3d11(tex, |dev, ctx, target| {
            let at = match self.opened.iter().position(|o| o.0 == shared.serial()) {
                Some(i) => i,
                None => {
                    let Ok(o) = Opened::new(dev, shared) else { return false };
                    if self.opened.len() >= OPENED_MAX {
                        self.opened.clear(); // textures of pictures long gone
                    }
                    self.opened.push((shared.serial(), o));
                    self.opened.len() - 1
                }
            };
            self.opened[at].1.copy_to(ctx, target)
        })
    }
}
