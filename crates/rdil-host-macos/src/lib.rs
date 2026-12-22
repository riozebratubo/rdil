//! rdil's Mac host (DIL's dil_app_macos.mm and dil/support/macos, R12): an NSWindow with
//! rdil's view, Metal (a CAMetalLayer) or OpenGL 4.1 core, display-link pacing, the backing
//! scale, input with the trackpad's gestures, the input method, the standard menus and an
//! app's own MenuBar in the screen's menu bar, Window elements and popups as windows of
//! their own, the pasteboard, the pickers, CoreText's faces.
//!
//! An app's main is the shape of DIL's dil_main (DECISIONS D68):
//!
//! ```ignore
//! include!(concat!(env!("OUT_DIR"), "/dil_app.rs"));   // dil_init_modules
//! include!(concat!(env!("OUT_DIR"), "/dil_host_app.rs"));   // DIL_MACOS_APP, dil_start
//! fn main() -> std::process::ExitCode {
//!     dil_start(|app| app.run::<blank::Blank>())
//! }
//! ```

#![cfg(target_os = "macos")]

#[cfg(feature = "accessibility")]
pub mod a11y;
mod app;
pub mod clipboard;
pub mod fonts;
pub mod input;
pub mod keys;
pub mod log;
mod options;
mod pick;
pub mod platform;
pub mod windows;

pub use app::{AppInfo, Application, quit, request_frame_from_anywhere, start, write_bmp};
pub use options::Options;
