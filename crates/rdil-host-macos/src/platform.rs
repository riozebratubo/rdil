//! The platform as a .dil reads it, on the Mac (DIL's dil_platform_desktop.cpp's Apple
//! branch and dil_platform_macos.mm): the app's folders, opening a URL, the standard
//! locations, full screen and keeping awake.
//!
//! The runtime calls its PlatformHost from inside a frame, while the host is busy: what
//! changes the window is noted and done once the frame is over.

use rdil_ui::Cx;
use std::cell::RefCell;
use std::rc::Rc;

pub use rdil_ui::screen::platform::Power;

/// Not known here, as in DIL (then `plugged` is true): work waiting for a charger runs.
pub fn power() -> Power {
    Power::default()
}

pub(crate) fn home() -> String {
    std::env::var("HOME").ok().filter(|h| !h.is_empty()).unwrap_or_else(|| "/tmp".to_string())
}

fn made(d: String) -> String {
    let _ = std::fs::create_dir_all(&d);
    d
}

/// ~/Library/Application Support/<id>
pub fn files_dir(id: &str) -> String {
    made(format!("{}/Library/Application Support/{id}", home()))
}

/// ~/Library/Caches/<id>
pub fn cache_dir(id: &str) -> String {
    made(format!("{}/Library/Caches/{id}", home()))
}

/// StandardLocation number -> its folders (NSSearchPathForDirectoriesInDomains'
/// user domain, which is these under the home folder).
pub fn standard_locations(kind: i32, id: &str) -> Vec<String> {
    let h = home();
    let under = |p: &str| vec![format!("{h}/{p}")];
    match kind {
        0 => under("Desktop"),
        1 => under("Documents"),
        2 => vec![format!("{h}/Library/Fonts"), "/Library/Fonts".into(), "/System/Library/Fonts".into()],
        3 => under("Applications"),
        4 => under("Music"),
        5 => under("Movies"),
        6 => under("Pictures"),
        7 => vec![std::env::var("TMPDIR").ok().filter(|t| !t.is_empty()).unwrap_or_else(|| "/tmp/".into())],
        8 => vec![h],
        9 | 17 => vec![files_dir(id)],
        10 => vec![cache_dir(id)],
        11 => under("Library/Application Support"),
        14 => under("Downloads"),
        15 => under("Library/Caches"),
        13 | 16 | 18 => under("Library/Preferences"),
        _ => Vec::new(),
    }
}

/// What the runtime asked of the host from inside a frame.
#[derive(Clone, Debug)]
pub(crate) enum Request {
    FullScreen(bool),
    KeepAwake(bool),
    /// the window with this root (None: the main one) to the screen of that index
    MoveToScreen(Option<rdil_ui::ItemId>, usize),
}

pub(crate) type Requests = Rc<RefCell<Vec<Request>>>;

struct Host {
    requests: Requests,
    id: &'static str,
    /// the app's files directory, which a shared path is under
    files: String,
    /// what a permission's answer comes back through
    poster: rdil_core::Poster<Cx>,
}

/// What a permission's name is about on the Mac: TCC's camera, microphone and Bluetooth
/// (DIL's tcc_of); every other reads as granted.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Tcc {
    None,
    Camera,
    Microphone,
    Bluetooth,
}

fn tcc_of(name: &str) -> Tcc {
    match name {
        "android.permission.CAMERA" => Tcc::Camera,
        "android.permission.RECORD_AUDIO" => Tcc::Microphone,
        n if n.contains("BLUETOOTH") => Tcc::Bluetooth,
        _ => Tcc::None,
    }
}

static ANSWERS: std::sync::Mutex<Option<rdil_core::Poster<Cx>>> = std::sync::Mutex::new(None);

fn answered(_granted: bool) {
    if let Some(p) = ANSWERS.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
        p.post(rdil_ui::screen::platform::permissions_changed);
    }
}

impl rdil_ui::screen::PlatformHost for Host {
    fn set_full_screen(&mut self, on: bool) {
        self.requests.borrow_mut().push(Request::FullScreen(on));
    }

    fn set_keep_awake(&mut self, on: bool) {
        self.requests.borrow_mut().push(Request::KeepAwake(on));
    }

    fn move_to_screen(&mut self, root: Option<rdil_ui::ItemId>, screen: usize) {
        self.requests.borrow_mut().push(Request::MoveToScreen(root, screen));
    }

    fn open_url(&mut self, url: &str) -> bool {
        rdil_sys::macos::appkit::open_url(url)
    }

    fn has_permission(&self, name: &str) -> bool {
        use rdil_sys::macos::avcapture::{Media, authorized, bluetooth_authorization};
        match tcc_of(name) {
            Tcc::Camera => authorized(Media::Camera),
            Tcc::Microphone => authorized(Media::Microphone),
            Tcc::Bluetooth => bluetooth_authorization() == 3,
            Tcc::None => true,
        }
    }

    /// DIL's hook_request: each asked of TCC where the app has its usage string (without
    /// one TCC ends the app at first use, so it is said instead).
    fn request_permissions(&mut self, names: &[String]) {
        use rdil_sys::macos::avcapture::{self as av, Media};
        *ANSWERS.lock().unwrap_or_else(|e| e.into_inner()) = Some(self.poster.clone());
        for n in names {
            match tcc_of(n) {
                t @ (Tcc::Camera | Tcc::Microphone) => {
                    let key = if t == Tcc::Camera { "NSCameraUsageDescription" } else { "NSMicrophoneUsageDescription" };
                    if !av::has_usage(key) {
                        rdil_core::log::error("dil", &format!("{n} needs its usage string in MacManifest.json \"usage\""));
                        continue;
                    }
                    av::request_access(if t == Tcc::Camera { Media::Camera } else { Media::Microphone }, answered);
                }
                Tcc::Bluetooth => {
                    if !av::has_usage("NSBluetoothAlwaysUsageDescription") {
                        rdil_core::log::error("dil", "Bluetooth needs its usage string in MacManifest.json \"usage\"");
                        continue;
                    }
                    if av::bluetooth_authorization() == 0 {
                        av::bluetooth_prompt();
                    }
                    // the answer comes when the app is active again (the host bumps the
                    // version on every return); once more after a moment
                    let p = self.poster.clone();
                    std::thread::spawn(move || {
                        std::thread::sleep(std::time::Duration::from_millis(1500));
                        p.post(rdil_ui::screen::platform::permissions_changed);
                    });
                }
                Tcc::None => {}
            }
        }
        self.poster.post(rdil_ui::screen::platform::permissions_changed);
    }

    /// DIL's hook_share: the system's picker beside the window, Finder if that cannot show.
    fn share(&mut self, paths: &[String], _mime: &str, text: &str, _title: &str) -> bool {
        let full: Vec<String> = paths.iter().map(|p| format!("{}/{}", self.files, p)).collect();
        rdil_sys::macos::appkit::share(&full, text)
    }

    fn standard_locations(&self, kind: i32) -> Vec<String> {
        standard_locations(kind, self.id)
    }
}

pub(crate) fn install(cx: &mut Cx, requests: Requests, id: &'static str) {
    let files = rdil_ui::screen::platform::files_dir(cx).to_string();
    let poster = rdil_core::PostHost::posted(cx).poster();
    rdil_ui::screen::set_host(cx, Box::new(Host { requests, id, files, poster }));
}

#[cfg(test)]
mod tests {
    #[test]
    fn locations() {
        let h = super::home();
        assert_eq!(super::standard_locations(14, "x"), vec![format!("{h}/Downloads")]);
        assert_eq!(super::standard_locations(2, "x").len(), 3);
        assert!(super::standard_locations(99, "x").is_empty());
    }
}
