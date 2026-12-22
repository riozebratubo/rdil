//! DIL's tests/desktop-system, the part a .dil reaches: a Process element (DIL's
//! process_test.cpp's `the_element_runs_a_program`, through rdilc's output) started from
//! a handler and heard in its handlers, frame by frame. autostart, volume, sysstats,
//! nowplaying and files are their crates' own tests (DIL's desktop_system_test.cpp's cases
//! there), as is rdil-process's engine (process_test.cpp).
//!
//!   .\tests\rdil-test.ps1 -Suites rdil-test-desktop-system/desktop_system_test

use rdil_test::screen::Screen;
use rdil_test::*;
use rdil_test_desktop_system::process_screen::ProcessScreen;
use rdil_test_desktop_system::taskbar_screen::TaskbarScreen;
use rdil_test_desktop_system::tray_screen::TrayScreen;
use std::cell::RefCell;
use std::rc::Rc;
use rdil_ui::generated::NoUp;
use std::time::{Duration, Instant};

/// A program that prints the variable the screen sets.
fn printer() -> (String, Vec<String>) {
    if cfg!(windows) { ("cmd".into(), vec!["/d".into(), "/c".into(), "echo %RDIL_X%".into()]) } else { ("sh".into(), vec!["-c".into(), "echo $RDIL_X".into()]) }
}

fn until(s: &mut Screen<ProcessScreen>, ms: u64, f: impl Fn(&ProcessScreen) -> bool) -> bool {
    let end = Instant::now() + Duration::from_millis(ms);
    loop {
        // what a host's loop runs before each frame: the tasks other threads posted
        rdil_core::post::run_posted(s.cx());
        s.frames(1);
        if f(s) {
            return true;
        }
        if Instant::now() > end {
            return false;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

rdil_test!(DesktopSystem, the_process_element_runs_a_program, {
    let mut s: Screen<ProcessScreen> = Screen::new();
    s.frames(1);
    verify!(!s.busy());
    let (program, args) = printer();
    s.call_with(|k, cx, c| k.fn_go(cx, c, &mut NoUp, program, args));
    verify!(until(&mut s, 10_000, |s| s.code() != -1));
    compare!(s.code(), 0);
    compare!(s.heard().trim_end(), "seven");
    compare!(s.starts(), 1);
    verify!(!s.busy());
    compare!(s.failed(), "");
});

rdil_test!(DesktopSystem, a_program_that_will_not_start_says_so, {
    let mut s: Screen<ProcessScreen> = Screen::new();
    s.call_with(|k, cx, c| k.fn_bad(cx, c, &mut NoUp));
    s.frames(2);
    verify!(s.failed().contains("rdil-no-such-program-here"));
    compare!(s.starts(), 0);
    compare!(s.code(), -1);
});

/// A window host that only records what the taskbar is told.
struct Bars(Rc<RefCell<Vec<String>>>);

impl rdil_ui::window::WindowHost for Bars {
    fn open(&mut self, _id: rdil_ui::window::WindowId, _w: &rdil_ui::window::WindowState) -> rdil_ui::values::SessionId {
        rdil_ui::values::SessionId::MAIN
    }
    fn close(&mut self, _id: rdil_ui::window::WindowId, _w: &rdil_ui::window::WindowState) {}
    fn taskbar_available(&self) -> bool {
        true
    }
    fn taskbar(&mut self, id: rdil_ui::window::WindowId, s: rdil_ui::taskbar::State) {
        let who = if id == rdil_ui::window::WindowId::MAIN { "main" } else { "tool" };
        self.0.borrow_mut().push(format!("{who} {:?} {}", s.mode, s.value));
    }
}

rdil_test!(DesktopSystem, every_taskbar_call_reaches_the_window_host, {
    let mut s: Screen<TaskbarScreen> = Screen::new();
    s.frames(1);
    // no host: not here
    verify!(!s.here());
    let log: Rc<RefCell<Vec<String>>> = Rc::default();
    rdil_ui::window::set_host(s.cx(), Box::new(Bars(log.clone())));
    s.frames(2);
    s.call_with(|k, cx, c| k.fn_go(cx, c, &mut NoUp));
    let want = [
        "main Indeterminate 0",
        "main Normal 40",
        // the same twice: once
        "main Paused 40",
        "main Error 40",
        "main Normal 100",
        "main None 0",
        // paused from none: full
        "main Paused 100",
        "tool Indeterminate 0",
        "tool Normal 30",
    ];
    compare!(log.borrow().clone(), want.iter().map(|w| w.to_string()).collect::<Vec<_>>());
});

// (On Windows the icon is really in the tray for the test's few frames.)
rdil_test!(DesktopSystem, the_tray_icon_shows_and_hears, {
    let mut s: Screen<TrayScreen> = Screen::new();
    s.frames(2);
    let st = rdil_tray::state();
    compare!(st.visible, cfg!(windows) || st.visible);
    compare!(st.tooltip, "server: 3 connected");
    compare!(st.title, "Server");
    compare!(st.menu.len(), 4);
    verify!(st.menu[1].separator);
    verify!(st.menu[2].checkable && !st.menu[2].checked);
    verify!(!st.menu[3].enabled);
    // the person picks "Quiet": the handler flips the app's state, the menu follows
    rdil_tray::triggered("quiet");
    s.frames(2);
    compare!(s.last(), "quiet");
    verify!(s.quiet());
    verify!(rdil_tray::state().menu[2].checked);
    rdil_tray::activated(rdil_tray::Reason::DoubleClick);
    s.frames(1);
    compare!(s.reason(), 2);
    s.call_with(|k, cx, c| k.set_tip(cx, c, "server: 4 connected".into()));
    s.frames(2);
    compare!(rdil_tray::state().tooltip, "server: 4 connected");
    s.call_with(|k, cx, c| k.fn_go_away(cx, c, &mut NoUp));
    s.frames(2);
    verify!(!rdil_tray::state().visible);
});

rdil_test_main!();
