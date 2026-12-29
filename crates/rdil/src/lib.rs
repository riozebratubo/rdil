//! rdil: DIL re-created in Rust. An app depends on this crate and turns on the
//! features it needs (see Cargo.toml and DECISIONS.md D7).
//!
//! The runtime crates are added stage by stage. `rdil::host` is the
//! platform's host: rdil-host-windows (R9), rdil-host-android (R10), rdil-host-linux (R11), rdil-host-macos (R12).
#![no_std]

#[cfg(target_os = "android")]
pub use rdil_host_android as host;
#[cfg(windows)]
pub use rdil_host_windows as host;
#[cfg(all(target_os = "linux", not(target_os = "android")))]
pub use rdil_host_linux as host;
#[cfg(target_os = "macos")]
pub use rdil_host_macos as host;

/// Networking (R14a): HTTP over the platform's stack, the .req runtime, WebSocket, sockets.
#[cfg(feature = "net")]
pub use rdil_net as net;
#[cfg(any(feature = "sql", feature = "sqlite_system"))]
pub use rdil_sql as sql;
#[cfg(feature = "zip")]
pub use rdil_zip as zip;
#[cfg(feature = "xml")]
pub use rdil_xml as xml;
#[cfg(feature = "doc")]
pub use rdil_doc as doc;
#[cfg(feature = "wav")]
pub use rdil_wav as wav;
/// QR codes made from text (D92).
#[cfg(feature = "qr")]
pub use rdil_qr as qr;
/// "Type to find": a typed needle matched against a name and scored.
#[cfg(feature = "search")]
pub use rdil_search as search;
#[cfg(feature = "pdfium")]
pub use rdil_pdfium as pdfium;
#[cfg(feature = "crypto")]
pub use rdil_crypto as crypto;
#[cfg(feature = "secret")]
pub use rdil_secret as secret;
/// NOTIFICATIONS (R14g): system notifications and their taps; started by dil_init_modules.
#[cfg(feature = "notifications")]
pub use rdil_notify as notify;
/// BACKGROUND_WORK and DOWNLOADS (R14g): tasks the system runs later, downloads.
#[cfg(feature = "background_work")]
pub use rdil_work as work;
/// ALARMS (R14g): an alarm clock's alarms (implies notifications and background work).
#[cfg(feature = "alarms")]
pub use rdil_alarm as alarm;
/// PUSH (R14g): Firebase Cloud Messaging.
#[cfg(feature = "push")]
pub use rdil_push as push;
/// KEEP_ALIVE (R14g): a foreground service that runs a task when content changes.
#[cfg(feature = "keep_alive")]
pub use rdil_keepalive as keepalive;
/// AUTOSTART (R14h): started at login.
#[cfg(feature = "autostart")]
pub use rdil_autostart as autostart;
/// SYSTEM_VOLUME (R14h): the master output volume.
#[cfg(feature = "system_volume")]
pub use rdil_volume as volume;
/// SYSTEM_STATS (R14h): CPU, memory, GPU, network, disk, battery.
#[cfg(feature = "system_stats")]
pub use rdil_sysstats as sysstats;
/// NOW_PLAYING (R14h): the system's media session.
#[cfg(feature = "now_playing")]
pub use rdil_nowplaying as nowplaying;
/// FILE_TOOLS (R14h): scan, meta-keeping writes, the trash.
#[cfg(feature = "file_tools")]
pub use rdil_files as files;
/// PROCESS (R14h): programs started and talked to; the Process element's class.
#[cfg(feature = "process")]
pub use rdil_process as process;
/// SYSTEM_TRAY (R14h): the tray icon; the SystemTrayIcon element's class.
#[cfg(feature = "system_tray")]
pub use rdil_tray as tray;
/// AUDIO (R14i): streams, the mixer, decoders, Player, Clip, Recorder, the elements.
#[cfg(feature = "audio")]
pub use rdil_audio as audio;
/// OCR (R14i): text out of pixels, Tesseract.
#[cfg(feature = "ocr")]
pub use rdil_ocr as ocr;
/// MEDIA_LIBRARY (R14i): the photo and video library.
#[cfg(feature = "media_library")]
pub use rdil_media as media;
/// VIDEO (R14i): video files through FFmpeg, and the Video element.
#[cfg(feature = "video")]
pub use rdil_video as video;
/// BLUETOOTH (R14i): BLE central, Classic RFCOMM, Link, the fake peripheral.
#[cfg(feature = "bluetooth")]
pub use rdil_bt as bt;

/// rdil's version, the same four parts as `rdil_version.txt` and DIL's
/// `dil_version.h` (D8). `build` is 0 for a three-part version.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub struct Version {
    pub major: u32,
    pub minor: u32,
    pub patch: u32,
    pub build: u32,
}

impl Version {
    /// DIL's encoding (`DIL_VERSION_HEX`): compares with `<` as a person reads it.
    pub const fn hex(self) -> u32 {
        self.major * 1_000_000 + self.minor * 10_000 + self.patch * 100 + self.build
    }
}

/// This rdil's version. `tools/check-version.ps1` keeps it equal to
/// `rdil_version.txt`, `Cargo.toml`'s `1.0.0+7` and `dil/dil_version.h`.
pub const VERSION: Version = Version { major: 1, minor: 0, patch: 0, build: 7 };

/// The version as text, three parts when `build` is 0, four otherwise.
pub const VERSION_STRING: &str = "1.0.0.7";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_matches_dil() {
        // dil_version.h: DIL_VERSION_HEX for 1.0.0.7
        assert_eq!(VERSION.hex(), 1_000_007);
    }
}

/// What dil2rdil could not translate (D77): the C++ stays beside it in a comment, and this
/// stands in for it. A debug build compiles and panics if it is reached; a release build
/// refuses to compile until it is written in Rust.
///
/// ```ignore
/// rdil::todo_cxx!("app::start_download: dil::net::Multipart")
/// ```
#[cfg(debug_assertions)]
#[macro_export]
macro_rules! todo_cxx {
    ($what:literal) => {
        ::core::todo!(concat!("dil2rdil did not translate ", $what))
    };
}

#[cfg(not(debug_assertions))]
#[macro_export]
macro_rules! todo_cxx {
    ($what:literal) => {
        ::core::compile_error!(concat!("dil2rdil did not translate ", $what, ": write it in Rust (see dil2rdil-report.md)"))
    };
}
