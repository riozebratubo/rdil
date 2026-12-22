//! Controls review 29 (2026-11-22) #4: ApplicationWindow.title reaches the main window's
//! state, which each desktop host turns into the caption -- DIL's
//! tests/regress/controls-1122c/controls_1122c_dtest.cpp against
//! screens/controls-1122c-probe.dil.

use rdil_test::screen::Screen;
use rdil_test::{compare, rdil_test, rdil_test_main};
use rdil_test_controls::style::controls_1122c_probe::Controls1122cProbe;
use rdil_ui::generated::NoUp;
use rdil_ui::window::{self, WindowId};

type S = Screen<Controls1122cProbe>;

fn title(s: &mut S) -> String {
    window::state(s.cx(), WindowId::MAIN).map(|w| w.title.clone()).unwrap_or_default()
}

rdil_test!(Review1122c, application_window_title_is_the_main_windows, {
    let mut s: S = Screen::new();
    s.frames(2);
    compare!(title(&mut s), "First"); // written at Component.onCompleted
    s.call_with(|k, cx, c| k.fn_dil_p_set_title(cx, c, &mut NoUp, "Notes - todo.txt".into()));
    s.frames(2);
    compare!(title(&mut s), "Notes - todo.txt");
    s.call_with(|k, cx, c| k.fn_dil_p_set_title(cx, c, &mut NoUp, String::new()));
    s.frames(2);
    compare!(title(&mut s), "");
});

rdil_test_main!();
