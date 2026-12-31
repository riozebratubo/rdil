//! The Mac (R12, D73): AppKit, CoreFoundation, CoreText and the rest that rdil's Mac host
//! calls, through the Objective-C runtime from Rust (no Objective-C source).
//!
//! - [`objc`]: messages, classes made at run time, blocks, pools, NSString.
//! - [`cf`]: the run loop's source, observer and timer, CVDisplayLink, power assertions,
//!   display numbers, dispatch.
//! - [`appkit`]: rdil's view, window and delegate classes; the windows; the loop.
//! - [`app`]: NSApplication, its delegate and menus; the system's look.
//! - [`ax`]: NSAccessibility for the main view (VoiceOver).
//! - [`pasteboard`], [`panels`], [`coretext`]: the clipboard, the pickers, system faces.
//! - [`synth`]: synthesized NSEvents for the probe (tests).

pub mod app;
pub mod appkit;
pub mod ax;
pub mod cf;
pub mod coretext;
/// `dlopen`, as on Linux (the preview's shell loads its world with it).
#[path = "../linux/dl.rs"]
#[allow(unused_macros, unused_imports)]
pub mod dl;
pub(crate) mod objc;
pub mod panels;
pub mod pasteboard;
pub mod synth;
pub mod network;
pub mod urlsession;
pub mod websocket;
pub mod keychain;
pub mod coreaudio;
pub mod imageio;
pub mod usernotify;
pub mod avcapture;
pub mod statusitem;
pub mod dock;
pub(crate) mod oneshot;
pub mod mediaremote;
pub mod queue;
pub mod corebluetooth;
pub mod deskctl;
pub mod launchd;
pub mod instance;
pub mod dates;
pub mod disks;
pub mod files;
pub mod fsevents;
pub mod apns;
pub mod usb;
pub mod workspace;
