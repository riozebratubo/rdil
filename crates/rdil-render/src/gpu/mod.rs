//! The GPU seam (DIL's dil_gpu.h): textures and drawing a list, by whichever backend the
//! app's cargo features pick (DECISIONS.md D16). The backends come in R5; until then, and in
//! the tests, the `null` backend keeps every texture's pixels in memory -- what a parity
//! check reads back to compare with DIL's uploads.

#[cfg(all(windows, feature = "d3d11"))]
pub mod d3d11;
#[cfg(any(all(feature = "gl", all(windows, feature = "d3d11")), all(feature = "gl", feature = "vulkan"), all(feature = "gl", all(any(target_os = "macos", target_os = "ios"), feature = "metal")), all(all(windows, feature = "d3d11"), feature = "vulkan"), all(all(windows, feature = "d3d11"), all(any(target_os = "macos", target_os = "ios"), feature = "metal")), all(feature = "vulkan", all(any(target_os = "macos", target_os = "ios"), feature = "metal"))))]
mod dispatch;
#[cfg(feature = "gl")]
pub mod gl;
#[cfg(all(any(target_os = "macos", target_os = "ios"), feature = "metal"))]
pub mod metal;
#[cfg(not(any(feature = "soft", feature = "gl", all(windows, feature = "d3d11"), feature = "vulkan", all(any(target_os = "macos", target_os = "ios"), feature = "metal"))))]
mod null;
#[cfg(any(feature = "gl", all(windows, feature = "d3d11"), feature = "vulkan"))]
mod shared;
#[cfg(feature = "vulkan")]
pub mod vulkan;

// The software renderer (DIL's DIL_SOFT): gpu's functions are its own, and it is the only
// backend of the build.
#[cfg(feature = "soft")]
pub mod soft;
#[cfg(feature = "soft")]
pub use soft::{create_texture, destroy_texture, generation, init, last_stats, lost, make_mipmapped, ready, render, render_to_rgba, shutdown, update_texture};
#[cfg(all(feature = "soft", any(feature = "gl", feature = "d3d11", feature = "vulkan", feature = "metal")))]
compile_error!("rdil-render: the `soft` feature is the software renderer alone; a GPU backend's feature (gl, d3d11, vulkan, metal) cannot be built with it");

// One backend: its functions are gpu's. More (a Windows host with the OpenGL fallback, a
// Linux host with Vulkan, a Mac with Metal, the preview): gpu's forward to whichever
// select() named, as DIL's dil_gpu.cpp does.
#[cfg(all(all(windows, feature = "d3d11"), not(any(feature = "gl", feature = "vulkan", all(any(target_os = "macos", target_os = "ios"), feature = "metal")))))]
pub use d3d11::{create_texture, destroy_texture, generation, init, last_stats, lost, make_mipmapped, ready, render, render_to_rgba, shutdown, update_texture};
#[cfg(any(all(feature = "gl", all(windows, feature = "d3d11")), all(feature = "gl", feature = "vulkan"), all(feature = "gl", all(any(target_os = "macos", target_os = "ios"), feature = "metal")), all(all(windows, feature = "d3d11"), feature = "vulkan"), all(all(windows, feature = "d3d11"), all(any(target_os = "macos", target_os = "ios"), feature = "metal")), all(feature = "vulkan", all(any(target_os = "macos", target_os = "ios"), feature = "metal"))))]
pub use dispatch::*;
#[cfg(all(feature = "gl", not(any(all(windows, feature = "d3d11"), feature = "vulkan", all(any(target_os = "macos", target_os = "ios"), feature = "metal")))))]
pub use gl::*;
#[cfg(all(all(any(target_os = "macos", target_os = "ios"), feature = "metal"), not(any(feature = "gl", all(windows, feature = "d3d11"), feature = "vulkan"))))]
pub use metal::{create_texture, destroy_texture, generation, init, last_stats, lost, make_mipmapped, ready, render, render_to_rgba, shutdown, update_texture};
#[cfg(not(any(feature = "soft", feature = "gl", all(windows, feature = "d3d11"), feature = "vulkan", all(any(target_os = "macos", target_os = "ios"), feature = "metal"))))]
pub use null::*;
#[cfg(all(feature = "vulkan", not(any(feature = "gl", all(windows, feature = "d3d11"), all(any(target_os = "macos", target_os = "ios"), feature = "metal")))))]
pub use vulkan::{create_texture, destroy_texture, generation, init, last_stats, lost, make_mipmapped, ready, render, render_to_rgba, shutdown, update_texture};

/// An RGBA texture something else draws into, a video's frames say. 0 when it cannot be made.
pub fn create_target_texture(w: i32, h: i32) -> crate::draw::TextureId {
    #[cfg(all(windows, feature = "d3d11"))]
    if drawn_with(Api::D3d11, true) {
        return d3d11::create_target_texture(w, h);
    }
    #[cfg(all(any(target_os = "macos", target_os = "ios"), feature = "metal"))]
    if metal_selected() {
        return metal::create_target_texture(w, h);
    }
    create_texture(w, h, Format::Rgba8, None)
}

/// Whether the frames are drawn with Metal.
pub fn metal_selected() -> bool {
    drawn_with(Api::Metal, cfg!(all(any(target_os = "macos", target_os = "ios"), feature = "metal")))
}

/// A VideoToolbox picture (a CVPixelBuffer) drawn into `tex`, one of
/// create_target_texture()'s, before the frame (D92 stage 4); `params` the video shader's
/// constants. False when the frames are drawn with something else, or it cannot be.
///
/// # Safety
/// `pixel_buffer` is a live CVPixelBufferRef.
#[cfg(any(target_os = "macos", target_os = "ios"))]
pub unsafe fn draw_pixel_buffer(tex: crate::draw::TextureId, pixel_buffer: *mut core::ffi::c_void, params: &[u8; 32]) -> bool {
    #[cfg(feature = "metal")]
    // SAFETY: the caller's promise, handed on.
    return metal_selected() && unsafe { metal::draw_pixel_buffer(tex, pixel_buffer, params) };
    #[cfg(not(feature = "metal"))]
    {
        let _ = (tex, pixel_buffer, params);
        false
    }
}

/// Whether the device the frames will be drawn with is still being made, on its thread.
pub fn device_pending() -> bool {
    #[cfg(all(windows, feature = "d3d11"))]
    return drawn_with(Api::D3d11, true) && d3d11::device_pending();
    #[cfg(not(all(windows, feature = "d3d11")))]
    false
}

/// The Direct3D 11 device the frames are drawn with; None when they are drawn with something
/// else, or it is not made yet.
#[cfg(windows)]
pub fn d3d11_device() -> Option<rdil_sys::d3d11::Device> {
    #[cfg(feature = "d3d11")]
    return if drawn_with(Api::D3d11, true) { d3d11::native_device() } else { None };
    #[cfg(not(feature = "d3d11"))]
    None
}

/// `draw` with the Direct3D 11 device, its context and the texture `tex` is: what draws into
/// one of create_target_texture()'s. False when there is none, or `draw` says so.
#[cfg(windows)]
pub fn draw_into_d3d11(tex: crate::draw::TextureId, draw: impl FnOnce(&rdil_sys::d3d11::Device, &rdil_sys::d3d11::Context, &rdil_sys::d3d11::Texture2d) -> bool) -> bool {
    #[cfg(feature = "d3d11")]
    return drawn_with(Api::D3d11, true) && d3d11::draw_into(tex, draw);
    #[cfg(not(feature = "d3d11"))]
    {
        let _ = (tex, draw);
        false
    }
}

/// `draw` with OpenGL's functions and `tex`'s own name, on the current context: what draws
/// into a texture with them, and puts back every state it changes. False when the frames are
/// drawn with something else, or `draw` says so.
pub fn draw_into_gl(tex: crate::draw::TextureId, draw: impl FnOnce(&rdil_sys::gl::Gl, u32) -> bool) -> bool {
    #[cfg(feature = "gl")]
    return gl_selected() && gl::draw_into(tex, draw);
    #[cfg(not(feature = "gl"))]
    {
        let _ = (tex, draw);
        false
    }
}

/// Whether the frames are drawn with OpenGL.
pub fn gl_selected() -> bool {
    drawn_with(Api::OpenGl, cfg!(feature = "gl"))
}

/// Whether `api` draws the frames: the one select() named where there are several backends,
/// else the only one there is (`only`: this build has it).
fn drawn_with(api: Api, only: bool) -> bool {
    #[cfg(any(all(feature = "gl", all(windows, feature = "d3d11")), all(feature = "gl", feature = "vulkan"), all(feature = "gl", all(any(target_os = "macos", target_os = "ios"), feature = "metal")), all(all(windows, feature = "d3d11"), feature = "vulkan"), all(all(windows, feature = "d3d11"), all(any(target_os = "macos", target_os = "ios"), feature = "metal")), all(feature = "vulkan", all(any(target_os = "macos", target_os = "ios"), feature = "metal"))))]
    return only && selected() == api;
    #[cfg(not(any(all(feature = "gl", all(windows, feature = "d3d11")), all(feature = "gl", feature = "vulkan"), all(feature = "gl", all(any(target_os = "macos", target_os = "ios"), feature = "metal")), all(all(windows, feature = "d3d11"), feature = "vulkan"), all(all(windows, feature = "d3d11"), all(any(target_os = "macos", target_os = "ios"), feature = "metal")), all(feature = "vulkan", all(any(target_os = "macos", target_os = "ios"), feature = "metal")))))]
    {
        let _ = api;
        only
    }
}

/// A ShaderEffect's Direct3D 11 bytecode, under the GLSL it stands for; nothing in a build
/// without that backend.
pub fn register_effect_bytecode(glsl: &str, code: &'static [u8]) {
    #[cfg(all(windows, feature = "d3d11"))]
    d3d11::register_shader(glsl, code);
    #[cfg(not(all(windows, feature = "d3d11")))]
    let _ = (glsl, code);
}

/// ...its SPIR-V, for Vulkan.
pub fn register_effect_spirv(glsl: &str, words: &'static [u32]) {
    #[cfg(feature = "vulkan")]
    vulkan::register_shader(glsl, words);
    #[cfg(not(feature = "vulkan"))]
    let _ = (glsl, words);
}

/// ...and its Metal source.
pub fn register_effect_msl(glsl: &str, msl: &'static str) {
    #[cfg(all(any(target_os = "macos", target_os = "ios"), feature = "metal"))]
    metal::register_shader(glsl, msl);
    #[cfg(not(all(any(target_os = "macos", target_os = "ios"), feature = "metal")))]
    let _ = (glsl, msl);
}

/// A shader variant's Direct3D 11 bytecode (`rdil_shaders::d3d11`) in a build that has that
/// backend, None in one that has not: an app pays only for the backends it names.
#[cfg(all(windows, feature = "d3d11"))]
macro_rules! d3d11_code {
    ($name:ident) => {
        Some(rdil_shaders::d3d11::$name)
    };
}
#[cfg(not(all(windows, feature = "d3d11")))]
macro_rules! d3d11_code {
    ($name:ident) => {
        None
    };
}
pub(crate) use d3d11_code;

/// A shader variant's SPIR-V (`rdil_shaders::spirv`) in a build with the Vulkan backend.
#[cfg(feature = "vulkan")]
macro_rules! spirv_code {
    ($name:ident) => {
        Some(rdil_shaders::spirv::$name)
    };
}
#[cfg(not(feature = "vulkan"))]
macro_rules! spirv_code {
    ($name:ident) => {
        None
    };
}
pub(crate) use spirv_code;

/// A shader variant's Metal source (`rdil_shaders::msl`) and its entry point, in a build
/// with the Metal backend.
#[cfg(all(any(target_os = "macos", target_os = "ios"), feature = "metal"))]
macro_rules! msl_code {
    ($name:ident, $entry:literal) => {
        (Some(rdil_shaders::msl::$name), Some($entry))
    };
}
#[cfg(not(all(any(target_os = "macos", target_os = "ios"), feature = "metal")))]
macro_rules! msl_code {
    ($name:ident, $entry:literal) => {
        (None::<&'static str>, None::<&'static str>)
    };
}
pub(crate) use msl_code;

/// Whether Direct3D 11 is the backend drawing: what ClearType text asks before it
/// rasterises three coverages a pixel (the LcdText variant is that backend's alone).
pub fn d3d11_selected() -> bool {
    #[cfg(any(all(feature = "gl", all(windows, feature = "d3d11")), all(feature = "gl", feature = "vulkan"), all(feature = "gl", all(any(target_os = "macos", target_os = "ios"), feature = "metal")), all(all(windows, feature = "d3d11"), feature = "vulkan"), all(all(windows, feature = "d3d11"), all(any(target_os = "macos", target_os = "ios"), feature = "metal")), all(feature = "vulkan", all(any(target_os = "macos", target_os = "ios"), feature = "metal"))))]
    return cfg!(all(windows, feature = "d3d11")) && selected() == Api::D3d11;
    #[cfg(not(any(all(feature = "gl", all(windows, feature = "d3d11")), all(feature = "gl", feature = "vulkan"), all(feature = "gl", all(any(target_os = "macos", target_os = "ios"), feature = "metal")), all(all(windows, feature = "d3d11"), feature = "vulkan"), all(all(windows, feature = "d3d11"), all(any(target_os = "macos", target_os = "ios"), feature = "metal")), all(feature = "vulkan", all(any(target_os = "macos", target_os = "ios"), feature = "metal")))))]
    cfg!(all(windows, feature = "d3d11"))
}

/// Which backend gpu's functions reach, in a build that carries more than one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Api {
    OpenGl,
    D3d11,
    /// Linux; GL stays the default
    Vulkan,
    /// the Mac
    Metal,
}

/// A texture's pixel format.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    /// one byte a pixel, sampled as white at that alpha (the font atlas)
    R8,
    /// four bytes, premultiplied by whoever uploads them
    Rgba8,
}

impl Format {
    pub fn bytes(self) -> usize {
        match self {
            Format::R8 => 1,
            Format::Rgba8 => 4,
        }
    }
}

/// What the last frame did with layers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FrameStats {
    pub layers_drawn: i32,
    pub layers_cached: i32,
    pub effect_passes: i32,
}
