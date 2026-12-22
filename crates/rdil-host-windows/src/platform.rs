//! The platform as a .dil reads it, on Windows (DIL's dil_platform_desktop.cpp and
//! dil_platform_win32.cpp, the parts the host itself needs): the app's folders, opening a
//! URL, full screen and keeping awake.
//!
//! The runtime calls its PlatformHost from inside a frame, while the host is busy: what
//! changes the window (full screen, keep-awake) is noted and done once the frame is over.

use crate::app::Request;
use rdil_ui::Cx;
use std::cell::RefCell;
use std::rc::Rc;

pub use rdil_ui::screen::platform::{Power, ScreenRect};

/// Whether the machine runs on mains and how full its battery is (GetSystemPowerStatus).
/// Cheap enough to ask before each background run.
pub fn power() -> Power {
    rdil_sys::sysstats::power().map_or_else(Power::default, |(plugged, level)| Power { known: true, plugged, level: level.unwrap_or(-1) })
}

/// The screen the pointer is on. May be asked before Application::run().
pub fn pointer_screen() -> Option<ScreenRect> {
    let p = rdil_sys::win::cursor_pos()?;
    let r = rdil_sys::win::monitor_of_point(p.x, p.y)?.rect;
    Some(ScreenRect { x: r.left, y: r.top, w: r.width(), h: r.height() })
}

/// The app's main window opens on this screen, so that full screen takes it: moved there,
/// centred and no larger. Called by the app's main function, before run().
pub fn start_on_screen(screen: &ScreenRect) {
    use rdil_sys::win as w;
    let h = crate::app::main_hwnd();
    let Some(r) = w::window_rect(h) else { return };
    let (ww, wh) = (r.width().min(screen.w), r.height().min(screen.h));
    w::set_window_pos(h, 0, screen.x + (screen.w - ww) / 2, screen.y + (screen.h - wh) / 2, ww, wh, w::SWP_NOZORDER | w::SWP_NOACTIVATE | w::SWP_NOOWNERZORDER);
}

/// A message and an OK button, for when there is no window to show it in; blocks until it
/// is dismissed.
pub fn message_box(title: &str, text: &str) {
    rdil_sys::win::message_box_info(text, title);
}

/// What system this is (DIL's fill_system on Windows): the version from RtlGetVersion, 
/// words for it ("Windows 11 Version 24H2"), the edition's name, the board's model and
/// maker, the DNS host name, the MachineGuid, and the machine's own processor.
pub fn system_info() -> rdil_ui::screen::SystemInfo {
    use rdil_sys::win;
    let mut s = rdil_ui::screen::SystemInfo { name: "Windows".into(), product_type: "windows".into(), arch: if cfg!(target_arch = "aarch64") { "arm64" } else { "x86_64" }.into(), ..Default::default() };
    // firmware fills these with blanks as often as not
    let reg = |sub: &str, name: &str| win::reg_string(true, sub, name).map(|v| v.trim_end_matches([' ', '\0']).to_owned()).unwrap_or_default();
    const CURRENT: &str = "SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion";
    let version = win::os_version();
    let build = version.map_or(0, |v| v.2);
    if let Some((major, minor, build, _workstation)) = version {
        s.version = format!("{major}.{minor}.{build}");
    }
    // "Windows 10 Pro": Windows 11 kept Windows 10's ProductName, so the build says which
    let mut name = reg(CURRENT, "ProductName");
    if build >= 22000 && name.starts_with("Windows 10") {
        name.replace_range(8..10, "11");
    }
    if !name.is_empty() {
        s.name = name;
    }
    const BIOS: &str = "HARDWARE\\DESCRIPTION\\System\\BIOS";
    s.model = reg(BIOS, "SystemProductName");
    s.manufacturer = reg(BIOS, "SystemManufacturer");
    s.host_name = win::computer_host_name();
    s.machine_id = win::reg_machine_string_view("SOFTWARE\\Microsoft\\Cryptography", "MachineGuid", false).unwrap_or_default();
    if let Some(arch) = win::native_arch() {
        s.arch = arch.into();
    }
    s
}

pub fn base_dir(id: &str) -> String {
    let root = std::env::var("LOCALAPPDATA").unwrap_or_default();
    if root.is_empty() {
        return String::new();
    }
    format!("{root}\\{id}")
}

fn dir_under(id: &str, leaf: &str) -> String {
    let base = base_dir(id);
    if base.is_empty() {
        return String::new();
    }
    let d = format!("{base}\\{leaf}");
    let _ = std::fs::create_dir_all(&d);
    d
}

pub fn files_dir(id: &str) -> String {
    dir_under(id, "files")
}

pub fn cache_dir(id: &str) -> String {
    dir_under(id, "cache")
}

struct Host {
    requests: Rc<RefCell<Vec<Request>>>,
    /// the app's files directory, which share paths are under
    files: String,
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

    /// DIL's share_file / share_files on Windows: the share UI (SHARE), else one file shown
    /// in Explorer.
    fn share(&mut self, paths: &[String], mime: &str, text: &str, title: &str) -> bool {
        let _ = mime;
        let full: Vec<String> = paths.iter().map(|p| format!("{}\\{}", self.files, p.replace('/', "\\"))).collect();
        #[cfg(feature = "share")]
        {
            let mut said = Vec::new();
            let ok = rdil_sys::share::share(crate::app::main_hwnd(), text, &full, title, &mut said);
            for l in said {
                rdil_core::log::warning("rdil", &l);
            }
            if ok {
                return true;
            }
        }
        #[cfg(not(feature = "share"))]
        let _ = title;
        // no share UI: one file alone is shown in the shell
        full.len() == 1 && text.is_empty() && rdil_sys::win::show_in_explorer(&full[0])
    }

    fn open_url(&mut self, url: &str) -> bool {
        // above 32 is success, by ShellExecute's own old convention
        rdil_sys::win::shell_open(url)
    }
}

pub(crate) fn install(cx: &mut Cx, requests: Rc<RefCell<Vec<Request>>>) {
    let files = rdil_ui::screen::platform::files_dir(cx).to_string();
    rdil_ui::screen::set_host(cx, Box::new(Host { requests, files }));
    rdil_ui::screen::clipboard::HOST.set(|| Box::new(crate::clipboard::Clipboard));
}

#[cfg(test)]
mod system_tests {
    /// This machine's facts, as DIL's fill_system reads them.
    #[test]
    fn power_and_the_pointers_screen() {
        let p = super::power();
        assert!(p.known && (-1..=100).contains(&p.level), "{p:?}");
        assert!(p.plugged || p.level >= 0, "unplugged only with a battery: {p:?}");
        // (None with no desktop to point at: a locked or service session)
        if let Some(s) = super::pointer_screen() {
            assert!(s.w > 0 && s.h > 0, "{s:?}");
        }
    }

    #[test]
    fn system_info_is_filled() {
        let s = super::system_info();
        assert!(s.version.starts_with("10.0."), "{}", s.version);
        assert!(s.name.starts_with("Windows 1"), "{}", s.name);
        assert!(!s.host_name.is_empty() && !s.machine_id.is_empty());
    }
}
