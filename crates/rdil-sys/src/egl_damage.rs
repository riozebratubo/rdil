//! What partial redraw asks of EGL, the same on every host that draws through it (DIL's
//! dil_egl_damage.h): which of a display's extensions it needs, and the entry points to
//! look up for them. The Linux and the Android bindings each read the list their own way
//! (a table of loaded functions, the NDK's own library); what the list means was written
//! out in both, and is here once.

use core::ffi::CStr;

/// Whether `name` is one of the space-separated `exts`: the whole word, since one
/// extension's name is the start of another's (EGL_KHR_swap_buffers_with_damage and its
/// EXT twin; EGL_EXT_buffer_age and EGL_EXT_buffer_age2 some day).
pub fn has_extension(exts: &[u8], name: &str) -> bool {
    exts.split(|b| *b == b' ').any(|e| e == name.as_bytes())
}

/// EGL_BUFFER_AGE_EXT; KHR_partial_update brings the same query (EGL_BUFFER_AGE_KHR).
pub const BUFFER_AGE_ATTRIBUTE: i32 = 0x313D;

/// What a display's extensions allow, and the entry points to look up for it
/// (eglGetProcAddress); None where there is none.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Caps {
    /// the surface says how old its buffer is
    pub age: bool,
    /// eglSetDamageRegionKHR: what the driver may leave as it was
    pub set_proc: Option<&'static CStr>,
    /// eglSwapBuffersWithDamageKHR / EXT: what the compositor redraws
    pub swap_proc: Option<&'static CStr>,
}

pub fn caps(exts: &[u8]) -> Caps {
    let partial = has_extension(exts, "EGL_KHR_partial_update");
    Caps {
        age: partial || has_extension(exts, "EGL_EXT_buffer_age"),
        set_proc: partial.then_some(c"eglSetDamageRegionKHR"),
        swap_proc: if has_extension(exts, "EGL_KHR_swap_buffers_with_damage") {
            Some(c"eglSwapBuffersWithDamageKHR")
        } else if has_extension(exts, "EGL_EXT_swap_buffers_with_damage") {
            Some(c"eglSwapBuffersWithDamageEXT")
        } else {
            None
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_is_a_whole_word() {
        let exts = b"EGL_EXT_buffer_age2 EGL_KHR_swap_buffers_with_damage_x EGL_KHR_surfaceless_context";
        assert!(!has_extension(exts, "EGL_EXT_buffer_age"));
        assert!(has_extension(exts, "EGL_KHR_surfaceless_context"));
        assert_eq!(caps(exts), Caps::default());
    }

    #[test]
    fn partial_update_brings_the_age_and_the_khr_swap_is_preferred() {
        let c = caps(b"EGL_KHR_partial_update EGL_EXT_swap_buffers_with_damage EGL_KHR_swap_buffers_with_damage");
        assert!(c.age);
        assert_eq!(c.set_proc, Some(c"eglSetDamageRegionKHR"));
        assert_eq!(c.swap_proc, Some(c"eglSwapBuffersWithDamageKHR"));
        let c = caps(b"EGL_EXT_buffer_age EGL_EXT_swap_buffers_with_damage");
        assert!(c.age && c.set_proc.is_none());
        assert_eq!(c.swap_proc, Some(c"eglSwapBuffersWithDamageEXT"));
    }
}
