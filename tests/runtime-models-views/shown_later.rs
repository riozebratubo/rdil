//! Buttons shown after the first frame (a global turns their holder visible) take taps
//! (an app's server's Edit layout panel, R19).
//!
//!   .\tests\rdil-test.ps1 -Suites rdil-test-runtime-models-views/shown_later

use rdil_test::screen::Screen;
use rdil_test::{expect_compare, rdil_test, rdil_test_main};
use rdil_test_runtime_models_views::shown_later::ShownLaterTest;

rdil_test!(ShownLater, shown_buttons_take_taps, {
    let mut s: Screen<ShownLaterTest> = Screen::new();
    s.settle(50);
    s.tap("#toggle");
    s.settle(50);
    s.tap("#plus");
    s.settle(20);
    expect_compare!(s.prop("#lroot", "taps"), "1");
    s.tap("#act");
    s.settle(20);
    expect_compare!(s.prop("#lroot", "sideTaps"), "1");
});

/// A mouse click as the Windows host scripts one (--click): press and release in one frame.
fn click_one_frame(s: &mut Screen<ShownLaterTest>, sel: &str) {
    use rdil_ui::input::{InputEvent, InputKind, LEFT_BUTTON, PointerDevice};
    let r = s.rect(sel);
    let (x, y) = (r.x + r.w * 0.5, r.y + r.h * 0.5);
    for kind in [InputKind::Press, InputKind::Release] {
        s.cx().tree.push_input(InputEvent { kind, device: PointerDevice::Mouse, button: LEFT_BUTTON, id: 0, x, y, ..InputEvent::default() });
    }
    s.frames(2);
}

rdil_test!(ShownLater, one_frame_mouse_clicks, {
    let mut s: Screen<ShownLaterTest> = Screen::new();
    s.settle(50);
    click_one_frame(&mut s, "#toggle");
    s.settle(50);
    click_one_frame(&mut s, "#plus");
    s.settle(20);
    expect_compare!(s.prop("#lroot", "taps"), "1");
    click_one_frame(&mut s, "#act");
    s.settle(20);
    expect_compare!(s.prop("#lroot", "sideTaps"), "1");
});

rdil_test_main!();
