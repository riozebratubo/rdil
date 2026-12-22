//! rdil's Windows host (DIL's dil_app_win32.cpp and dil/support's win32 layer): a Win32
//! window, Direct3D 11 (or OpenGL), DWM-paced frames, DPI, input, the input method.
//!
//! An app's main is the shape of DIL's dil_main (DECISIONS D68):
//!
//! ```ignore
//! include!(concat!(env!("OUT_DIR"), "/dil_app.rs"));   // dil_init_modules, DIL_WIN_APP, dil_start
//! fn main() -> std::process::ExitCode {
//!     dil_start(|app| app.run::<blank::Blank>())
//! }
//! ```

#![cfg(windows)]

mod app;
mod frames;
pub mod appbar;
pub mod clipboard;
pub mod desktop;
pub mod drop;
pub mod log;
mod options;
pub mod pick;
pub mod platform;
pub mod screens;
pub mod instance;
pub mod taskbar;
pub use rdil_sys::tray;
mod surface;
#[cfg(feature = "accessibility")]
pub mod uia;
pub mod win32;
pub mod windows;

pub use app::{AppInfo, Application, add_copydata_hook, app_info, main_window_class, quit, request_frame_from_anywhere, start, write_bmp};
pub use options::Options;
pub use surface::{Api, Surface, SurfaceOptions, composition_period};
