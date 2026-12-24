//! A divider dragged, then the pane's + button clicked: the menu opens at the button and
//! the divider stays, against screens/split-menu-probe.dil (PopRoaster, 2026-12-24: the
//! click put the divider back, and the menu where the button was before that). DIL's
//! tests/controls-core/split_menu_probe_dtest.cpp.

use rdil_test::screen::{Screen, ScreenOptions};
use rdil_test::{expect2, rdil_test, rdil_test_main};
use rdil_test_controls::style::split_menu_probe::SplitMenuProbe;
use rdil_ui::generated::NoUp;

type S = Screen<SplitMenuProbe>;

fn screen(scale: f32) -> S {
    rdil_test_controls::install_font();
    let mut s = S::with(ScreenOptions { width: 1000.0, height: 700.0, scale, ..Default::default() });
    s.frames(5);
    s
}

/// The left pane's width, in dp.
fn left(s: &mut S, scale: f32) -> f32 {
    s.rect("#left").w / scale
}

/// Drags the divider by `by`, clicks the + and checks both the divider and the menu.
fn drag_and_open(s: &mut S, scale: f32, by: f32) {
    let w0 = left(s, scale);
    s.mouse_drag(w0 + 0.5, 300.0, w0 + 0.5 + by, 300.0, 10);
    s.frames(10);
    let w1 = left(s, scale);
    expect2!((w1 - (w0 + by)).abs() < 3.0, format!("the drag moved the divider: {w0} to {w1}"));
    s.tap("#plus");
    s.frames(30);
    let f = rdil_ui::popup::top_frame(s.cx());
    let (w2, right) = (left(s, scale), (f.x + f.w) / scale);
    expect2!(f.w > 0.0, "the menu is up");
    expect2!((w2 - w1).abs() < 1.0, format!("the divider stayed: {w1}, then {w2}"));
    expect2!((right - (w1 - 10.0)).abs() < 2.0, format!("the menu ends at the button's right edge: {right} of {}", w1 - 10.0));
    s.key(rdil_ui::keys::Key_Escape, 0, "");
    s.frames(30);
}

rdil_test!(SplitMenu, bound, {
    for scale in [1.0, 1.25] {
        drag_and_open(&mut screen(scale), scale, 120.0);
    }
});

rdil_test!(SplitMenu, restored, {
    let mut s = screen(1.0);
    s.call_with(|k, cx, c| k.fn_restore(cx, c, &mut NoUp));
    s.frames(5);
    drag_and_open(&mut s, 1.0, 120.0);
});

// A binding with something new to say is still heard: the box resized.
rdil_test!(SplitMenu, second_drag_and_resize, {
    let mut s = screen(1.0);
    drag_and_open(&mut s, 1.0, 60.0);
    drag_and_open(&mut s, 1.0, 60.0);
    s.set_size(1200.0, 700.0);
    s.frames(10);
    let w = left(&mut s, 1.0);
    expect2!((w - 300.0).abs() < 1.0, format!("a quarter of the new width: {w}"));
});

// The window on a monitor of another scale: the same share, dragged.
rdil_test!(SplitMenu, scale_change, {
    let mut s = screen(1.0);
    s.mouse_drag(250.5, 300.0, 370.5, 300.0, 10);
    s.frames(5);
    s.set_scale(1.5);
    s.frames(10);
    let w = left(&mut s, 1.5);
    expect2!((w - 370.0).abs() < 2.0, format!("the divider stayed: {w}"));
});

rdil_test_main!();
