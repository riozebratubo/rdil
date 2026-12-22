//! gpu's functions when a build carries more than one backend (DIL's dil_gpu.cpp under
//! DIL_GPU_DISPATCH): each forwards to OpenGL (`gl`), Direct3D 11 (`d3d11`), Vulkan
//! (`vulkan`) or Metal (`metal`), whichever [`select`] named. A build with one backend never compiles this.

use super::{Api, Format, FrameStats};
use crate::draw::{DrawList, TextureId};
use std::cell::Cell;

#[cfg(feature = "gl")]
pub use super::gl::{gl_begin, gl_begin_partial, gl_read_rgb, set_gl};

/// OpenGL until told, where the build has it; else the first backend it has.
const DEFAULT: Api = if cfg!(feature = "gl") {
    Api::OpenGl
} else if cfg!(all(windows, feature = "d3d11")) {
    Api::D3d11
} else if cfg!(feature = "vulkan") {
    Api::Vulkan
} else {
    Api::Metal
};

thread_local! {
    static API: Cell<Api> = const { Cell::new(DEFAULT) };
}

/// Which backend the functions below reach. Before init().
pub fn select(api: Api) {
    API.with(|a| a.set(api));
}

pub fn selected() -> Api {
    API.with(|a| a.get())
}

macro_rules! forward {
    ($($(#[$doc:meta])* fn $name:ident($($arg:ident: $ty:ty),*) $(-> $ret:ty)?;)*) => {$(
        $(#[$doc])*
        pub fn $name($($arg: $ty),*) $(-> $ret)? {
            match selected() {
                #[cfg(all(windows, feature = "d3d11"))]
                Api::D3d11 => super::d3d11::$name($($arg),*),
                #[cfg(feature = "vulkan")]
                Api::Vulkan => super::vulkan::$name($($arg),*),
                #[cfg(all(any(target_os = "macos", target_os = "ios"), feature = "metal"))]
                Api::Metal => super::metal::$name($($arg),*),
                #[cfg(feature = "gl")]
                _ => super::gl::$name($($arg),*),
                // (no OpenGL here: the first of the others the build has)
                #[cfg(all(not(feature = "gl"), all(windows, feature = "d3d11")))]
                _ => super::d3d11::$name($($arg),*),
                #[cfg(all(not(feature = "gl"), not(all(windows, feature = "d3d11"))))]
                _ => super::vulkan::$name($($arg),*),
            }
        }
    )*};
}

forward! {
    fn init() -> bool;
    fn shutdown();
    fn lost();
    fn generation() -> i32;
    fn ready() -> bool;
    fn create_texture(w: i32, h: i32, fmt: Format, pixels: Option<&[u8]>) -> TextureId;
    fn update_texture(tex: TextureId, x: i32, y: i32, w: i32, h: i32, fmt: Format, pixels: &[u8]);
    fn destroy_texture(tex: TextureId);
    fn make_mipmapped(tex: TextureId) -> bool;
    fn render(dl: &DrawList, fb_w: i32, fb_h: i32);
    fn render_to_rgba(dl: &DrawList, w: i32, h: i32, rgba: &mut Vec<u8>) -> bool;
    fn last_stats() -> FrameStats;
}
