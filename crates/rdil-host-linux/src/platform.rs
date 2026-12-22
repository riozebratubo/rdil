//! The platform as a .dil reads it, on Linux (DIL's dil_platform_desktop.cpp and the
//! parts of dil_platform_linux.cpp the host itself needs): the app's folders, opening a
//! URL, full screen and keeping awake.
//!
//! The runtime calls its PlatformHost from inside a frame, while the host is busy: what
//! changes the window is noted and done once the frame is over.

use rdil_ui::Cx;
use std::cell::RefCell;
use std::rc::Rc;

pub use rdil_ui::screen::platform::{Power, ScreenRect};

/// One entry of /sys/class/power_supply, as its files read.
#[derive(Default)]
struct Supply {
    kind: String,
    scope: String,
    online: String,
    status: String,
    capacity: String,
}

/// Any mains supply online, else any battery not discharging. A battery whose scope is
/// "Device" is a mouse's or a headset's, not this machine's.
fn power_of(supplies: &[Supply]) -> Power {
    let own = || supplies.iter().filter(|s| s.scope != "Device");
    let batteries = || own().filter(|s| s.kind == "Battery");
    let mains = own().any(|s| s.kind == "Mains" && s.online == "1");
    let charging = batteries().any(|s| matches!(s.status.as_str(), "Charging" | "Full" | "Not charging"));
    Power {
        known: own().next().is_some(),
        plugged: mains || charging || batteries().next().is_none(),
        level: batteries().filter_map(|s| s.capacity.parse().ok()).next_back().unwrap_or(-1),
    }
}

/// Whether the machine runs on mains and how full its battery is (/sys/class/power_supply).
/// Cheap enough to ask before each background run.
pub fn power() -> Power {
    let Ok(dir) = std::fs::read_dir("/sys/class/power_supply") else { return Power::default() };
    let supplies: Vec<Supply> = dir
        .flatten()
        .map(|e| {
            let read = |name: &str| std::fs::read_to_string(e.path().join(name)).map(|t| t.trim().to_string()).unwrap_or_default();
            Supply { kind: read("type"), scope: read("scope"), online: read("online"), status: read("status"), capacity: read("capacity") }
        })
        .collect();
    power_of(&supplies)
}

/// The screen the pointer is on. May be asked before Application::run(). None when the
/// system does not say: under Wayland an app cannot know where the pointer is until its
/// window has it.
pub fn pointer_screen() -> Option<ScreenRect> {
    if crate::display::wants_wayland("") {
        return None;
    }
    let x = rdil_sys::linux::x11::Connection::open()?; // a short connection of its own
    let (px, py, _) = x.query_pointer()?;
    let on = x.outputs().into_iter().find(|o| (o.x..o.x + o.w).contains(&px) && (o.y..o.y + o.h).contains(&py))?;
    Some(ScreenRect { x: on.x, y: on.y, w: on.w, h: on.h })
}

thread_local! {
    static START: std::cell::Cell<Option<ScreenRect>> = const { std::cell::Cell::new(None) };
}

/// The app's main window opens on this screen, so that full screen takes it. X11; under
/// Wayland the compositor picks, and this does nothing. Called by the app's main function,
/// before run().
pub fn start_on_screen(screen: &ScreenRect) {
    START.set(Some(*screen));
}

/// What start_on_screen() asked for, once, for run().
pub(crate) fn start_screen() -> Option<ScreenRect> {
    START.take()
}

/// A message and an OK button, for when there is no window to show it in; blocks until it
/// is dismissed. zenity or kdialog when there is one; the text always goes to stderr too.
pub fn message_box(title: &str, text: &str) {
    eprintln!("{text}");
    if ["DISPLAY", "WAYLAND_DISPLAY"].iter().all(|v| std::env::var_os(v).is_none_or(|d| d.is_empty())) {
        return;
    }
    let zenity = ["--info".to_string(), "--no-markup".to_string(), format!("--title={title}"), format!("--text={text}")];
    if std::process::Command::new("zenity").args(zenity).status().is_err() {
        let _ = std::process::Command::new("kdialog").args(["--title", title, "--msgbox", text]).status();
    }
}

fn home() -> String {
    std::env::var("HOME").ok().filter(|h| !h.is_empty()).unwrap_or_else(|| "/tmp".to_string())
}

/// $`var`, else `$HOME`/`fallback`.
pub fn xdg_dir(var: &str, fallback: &str) -> String {
    std::env::var(var).ok().filter(|v| v.starts_with('/')).unwrap_or_else(|| format!("{}/{fallback}", home()))
}

fn dir_under(root: String, id: &str, leaf: &str) -> String {
    let d = format!("{root}/{id}/{leaf}");
    let _ = std::fs::create_dir_all(&d);
    d
}

/// $XDG_DATA_HOME/<id>/files
pub fn files_dir(id: &str) -> String {
    dir_under(xdg_dir("XDG_DATA_HOME", ".local/share"), id, "files")
}

/// $XDG_CACHE_HOME/<id>/cache
pub fn cache_dir(id: &str) -> String {
    dir_under(xdg_dir("XDG_CACHE_HOME", ".cache"), id, "cache")
}

/// Dil.openUrlExternally(): the desktop's opener. False when it could not be started.
pub fn open_url(url: &str) -> bool {
    if url.is_empty() || url.starts_with('-') {
        return false;
    }
    let mut c = std::process::Command::new("xdg-open");
    c.arg(url).env_remove("XDG_ACTIVATION_TOKEN").env_remove("DESKTOP_STARTUP_ID").stdin(std::process::Stdio::null());
    match c.spawn() {
        Ok(mut child) => {
            // reaped, so it is no zombie until the app exits
            std::thread::spawn(move || {
                let _ = child.wait();
            });
            true
        }
        Err(_) => false,
    }
}

/// StandardLocation number -> a folder, from the text of ~/.config/user-dirs.dirs
/// (xdg-user-dir's semantics). None for a kind with no entry, or one turned off.
fn user_dir(text: &str, home: &str, kind: i32) -> Option<String> {
    let key = match kind {
        0 => "XDG_DESKTOP_DIR",
        1 => "XDG_DOCUMENTS_DIR",
        4 => "XDG_MUSIC_DIR",
        5 => "XDG_VIDEOS_DIR",
        6 => "XDG_PICTURES_DIR",
        14 => "XDG_DOWNLOAD_DIR",
        _ => return None,
    };
    let mut found = None;
    for line in text.lines() {
        let Some(v) = line.trim_start().strip_prefix(key).and_then(|r| r.trim_start().strip_prefix('=')) else { continue };
        let v = v.trim_start();
        found = Some(match v.strip_prefix('"') {
            Some(q) => {
                let mut out = String::new();
                let mut chars = q.chars();
                while let Some(c) = chars.next() {
                    match c {
                        '"' => break,
                        '\\' => out.extend(chars.next()),
                        c => out.push(c),
                    }
                }
                out
            }
            None => v.to_string(),
        });
    }
    let found = found?;
    let found = found.strip_prefix("$HOME").map_or_else(|| found.clone(), |rest| format!("{home}{rest}"));
    // $HOME itself is a folder the person turned off
    (found.starts_with('/') && found.trim_end_matches('/') != home).then_some(found)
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
    /// the app's files folder, which a shared path is under
    files: String,
    requests: Requests,
}

impl rdil_ui::screen::PlatformHost for Host {
    fn set_full_screen(&mut self, on: bool) {
        self.requests.borrow_mut().push(Request::FullScreen(on));
    }

    /// The desktop has no share UI: one file alone is saved where the person says and shown
    /// in the file manager (DIL's Services::share_file).
    fn share(&mut self, paths: &[String], _mime: &str, text: &str, title: &str) -> bool {
        let [path] = paths else { return false };
        text.is_empty() && crate::portal::with(|s| s.share_file(&format!("{}/{path}", self.files), title)).unwrap_or(false)
    }

    fn set_keep_awake(&mut self, on: bool) {
        self.requests.borrow_mut().push(Request::KeepAwake(on));
    }

    fn move_to_screen(&mut self, root: Option<rdil_ui::ItemId>, screen: usize) {
        self.requests.borrow_mut().push(Request::MoveToScreen(root, screen));
    }

    fn open_url(&mut self, url: &str) -> bool {
        crate::portal::with(|s| s.open_url(url)).unwrap_or_else(|| open_url(url))
    }

    fn standard_locations(&self, kind: i32) -> Vec<String> {
        let file = format!("{}/user-dirs.dirs", xdg_dir("XDG_CONFIG_HOME", ".config"));
        std::fs::read_to_string(file).ok().and_then(|t| user_dir(&t, &home(), kind)).into_iter().collect()
    }
}

pub(crate) fn install(cx: &mut Cx, files: &str, requests: Requests) {
    rdil_ui::screen::set_host(cx, Box::new(Host { files: files.to_string(), requests }));
}

#[cfg(test)]
mod tests {
    use super::{Power, Supply, power_of, user_dir};

    #[test]
    fn power_supplies() {
        let s = |kind: &str, scope: &str, online: &str, status: &str, capacity: &str| Supply { kind: kind.into(), scope: scope.into(), online: online.into(), status: status.into(), capacity: capacity.into() };
        let laptop = |status| s("Battery", "System", "", status, "71");
        // nothing there (a desktop, most virtual machines): taken as plugged in
        assert_eq!(power_of(&[]), Power { known: false, plugged: true, level: -1 });
        assert_eq!(power_of(&[laptop("Discharging"), s("Mains", "", "0", "", "")]), Power { known: true, plugged: false, level: 71 });
        assert_eq!(power_of(&[laptop("Discharging"), s("Mains", "", "1", "", "")]), Power { known: true, plugged: true, level: 71 });
        assert_eq!(power_of(&[laptop("Not charging")]), Power { known: true, plugged: true, level: 71 });
        // a wireless mouse's battery is not the machine's
        let mouse = || s("Battery", "Device", "", "Discharging", "40");
        assert_eq!(power_of(&[mouse()]), Power { known: false, plugged: true, level: -1 });
        assert_eq!(power_of(&[laptop("Charging"), mouse()]), Power { known: true, plugged: true, level: 71 });
    }

    #[test]
    fn user_dirs_file() {
        let text = "# comment\nXDG_DOWNLOAD_DIR=\"$HOME/Down\\\"loads\"\nXDG_MUSIC_DIR=\"$HOME/\"\nXDG_VIDEOS_DIR=\"relative\"\nXDG_PICTURES_DIR=/srv/pics\n";
        assert_eq!(user_dir(text, "/home/u", 14), Some("/home/u/Down\"loads".to_string()));
        assert_eq!(user_dir(text, "/home/u", 6), Some("/srv/pics".to_string()));
        // turned off ($HOME itself), not absolute, absent, no such kind
        assert_eq!(user_dir(text, "/home/u", 4), None);
        assert_eq!(user_dir(text, "/home/u", 5), None);
        assert_eq!(user_dir(text, "/home/u", 0), None);
        assert_eq!(user_dir(text, "/home/u", 3), None);
    }
}
