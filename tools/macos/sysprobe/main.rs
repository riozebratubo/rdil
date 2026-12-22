//! The Mac's system pieces, probed (see Cargo.toml). The screen (sysprobe.dil) shows a tray
//! icon and an AppBarWindow and logs what comes back; this file drives the rest on a clock
//! and logs what AppKit answered ("I/probe: ..."). tools/macos/sys-test.sh reads the log.
//!
//! - no argument: what runs with no one at the machine (the tray's menu pressed, the bar
//!   docked and moved, the Dock's progress, TCC read, links), then it ends;
//! - `--hands`: what asks the person (notification permission and one shown, the share
//!   picker, the camera's permission and picture), then it stays up for `--stay` seconds.

#[cfg(target_os = "macos")]
mod app {
    include!(concat!(env!("OUT_DIR"), "/dil_app.rs"));
    include!(concat!(env!("OUT_DIR"), "/dil_host_app.rs"));

    use rdil_sys::macos::appkit::{self as ak, ViewId};
    use rdil_sys::macos::{dock, statusitem};
    use rdil_ui::Cx;

    fn say(s: &str) {
        rdil_core::log::info("probe", s);
    }

    fn arg_after(name: &str) -> Option<String> {
        let a: Vec<String> = std::env::args().collect();
        a.iter().position(|x| x == name).and_then(|i| a.get(i + 1).cloned())
    }

    /// The unattended script: one step at each of these seconds.
    fn unattended(cx: &mut Cx, step: u32) -> bool {
        match step {
            2 => say(&format!("tray menu {:?}", statusitem::shown_menu())),
            3 => say(&format!("tray press hello {}", statusitem::press(&[0]))),
            4 => say(&format!("tray press deep {}", statusitem::press(&[2, 0]))),
            5 => {
                rdil_ui::taskbar::set(cx, 40.0, None);
                say(&format!("taskbar available {}", rdil_ui::taskbar::available(cx)));
            }
            6 => {
                let (m, v, up) = dock::shown();
                say(&format!("dock {m:?} {v} view {up}"));
                rdil_ui::taskbar::start(cx, None);
            }
            7 => {
                let (m, _, up) = dock::shown();
                say(&format!("dock {m:?} view {up}"));
                rdil_ui::taskbar::error(cx, None);
            }
            8 => {
                let (m, _, up) = dock::shown();
                say(&format!("dock {m:?} view {up}"));
                rdil_ui::taskbar::end(cx, None);
            }
            9 => {
                let (m, _, up) = dock::shown();
                say(&format!("dock {m:?} view {up}"));
                let p = |n: &str| rdil_ui::screen::platform::has_permission(cx, n);
                say(&format!("tcc camera {} microphone {} bluetooth {} other {}", p("android.permission.CAMERA"), p("android.permission.RECORD_AUDIO"), p("android.permission.BLUETOOTH_CONNECT"), p("android.permission.INTERNET")));
                say(&format!("photo can {}", rdil_ui::pick::can_capture_photo(cx)));
            }
            10 => {
                // the work area a menu opens in leaves the docked bar out (it moved to the top)
                let wa = ak::work_area(Some(ViewId::MAIN), None);
                let screen = ak::screens().first().map(|s| s.visible);
                say(&format!("work area {wa:?} screen visible {screen:?}"));
            }
            14 => return false,
            _ => {}
        }
        true
    }

    /// What asks the person: each step waits for the one before.
    fn hands(cx: &mut Cx, step: u32) {
        match step {
            2 => {
                say(&format!("notify permitted {} status {}", rdil_ui::screen::notify::permitted(cx), rdil_sys::macos::usernotify::status()));
                rdil_ui::screen::notify::request_permission(cx);
            }
            20 => {
                say(&format!("notify permitted {} status {} error {:?}", rdil_ui::screen::notify::permitted(cx), rdil_sys::macos::usernotify::status(), rdil_sys::macos::usernotify::last_error()));
                let id = rdil_ui::screen::notify::show(cx, "rdil sysprobe", "A notification from the Mac probe: click it", "probe:payload");
                say(&format!("notify id {id}"));
                rdil_ui::screen::notify::set_tap_hook(cx, Some(|_cx, t| say(&format!("notify tapped id {} payload {}", t.id, t.payload))));
            }
            40 => {
                let files = rdil_ui::screen::platform::files_dir(cx).to_string();
                let _ = std::fs::write(format!("{files}/shared.txt"), "rdil sysprobe");
                say(&format!("share {}", rdil_ui::screen::platform::share_file(cx, "shared.txt", "text/plain", "SysProbe")));
            }
            55 => {
                let ok = rdil_ui::pick::capture_photo(cx, "photo.jpg", |_cx, r| say(&format!("photo ok {} error {}", r.ok, r.error)));
                say(&format!("photo asked {ok}"));
            }
            _ => {}
        }
    }

    pub fn run() -> std::process::ExitCode {
        let with_hands = std::env::args().any(|a| a == "--hands");
        let stay: u32 = arg_after("--stay").and_then(|s| s.parse().ok()).unwrap_or(90);
        let mut last = 0u32;
        let t0 = ak::now();
        dil_start(|app| {
            app.run_with::<sysprobe::Sysprobe>(move |cx| {
                cx.tree.want_next_frame();
                let s = (ak::now() - t0) as u32;
                if s == last {
                    return;
                }
                last = s;
                if with_hands {
                    hands(cx, s);
                    if s >= stay {
                        say("done");
                        rdil::host::quit();
                    }
                } else if !unattended(cx, s) {
                    say("done");
                    rdil::host::quit();
                }
            })
        })
    }
}

#[cfg(target_os = "macos")]
fn main() -> std::process::ExitCode {
    app::run()
}

#[cfg(not(target_os = "macos"))]
fn main() {}
