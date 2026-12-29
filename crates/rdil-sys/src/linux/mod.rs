//! Linux, by hand (D6): what rdil's Linux host and tests call. Every library but the C
//! library is loaded at run time (dl.rs), as DIL's.

pub mod audio;
#[cfg(target_pointer_width = "64")]
pub mod camera;
pub mod curl;
pub mod deskctl;
pub mod dl;
pub mod egl;
pub mod fontconfig;
pub mod heif;
pub mod inotify;
pub mod pixbuf;
pub mod sys;
pub mod usbfs;
pub mod wayland;
pub mod x11;
pub mod xkb;
