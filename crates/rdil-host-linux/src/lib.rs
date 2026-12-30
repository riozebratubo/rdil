//! rdil's Linux host (DIL's dil_app_linux.cpp and dil/support/linux): a Wayland or X11
//! window, OpenGL through EGL (or Vulkan), frame-callback pacing, scale, input, the input
//! method, the clipboard, drag and drop, and the desktop portals over D-Bus. Every desktop
//! library is loaded at run time.
//!
//! An app's main is the shape of DIL's dil_main (DECISIONS D68):
//!
//! ```ignore
//! include!(concat!(env!("OUT_DIR"), "/dil_app.rs"));   // dil_init_modules, DIL_LINUX_APP, dil_start
//! fn main() -> std::process::ExitCode {
//!     dil_start(|app| app.run::<blank::Blank>())
//! }
//! ```

#![cfg(all(target_os = "linux", not(target_os = "android")))]

#[cfg(feature = "accessibility")]
mod a11y;
mod app;
pub mod clipboard;
pub mod display;
mod entry;
pub mod fonts;
pub mod keys;
pub mod log;
mod options;
pub mod platform;
mod portal;
pub mod session;
mod wayland;
pub mod windows;
mod x11;

pub use app::{AppInfo, Application, quit, request_frame_from_anywhere, start, write_bmp};
pub use options::Options;
