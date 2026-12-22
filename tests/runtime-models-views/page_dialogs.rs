//! A Page's body and footer buttons take clicks with closed dialogs at the root
//! (an app's server window, R19).
//!
//!   .\tests\rdil-test.ps1 -Suites rdil-test-runtime-models-views/page_dialogs

use rdil_test::screen::Screen;
use rdil_test::{expect_compare, rdil_test, rdil_test_main};
use rdil_test_runtime_models_views::page_dialogs::PageDialogsTest;

/// A mouse click as the Windows host scripts one (--click): press and release in one frame.
fn click_one_frame(s: &mut Screen<PageDialogsTest>, sel: &str) {
    use rdil_ui::input::{InputEvent, InputKind, LEFT_BUTTON, PointerDevice};
    let r = s.rect(sel);
    let (x, y) = (r.x + r.w * 0.5, r.y + r.h * 0.5);
    for kind in [InputKind::Press, InputKind::Release] {
        s.cx().tree.push_input(InputEvent { kind, device: PointerDevice::Mouse, button: LEFT_BUTTON, id: 0, x, y, ..InputEvent::default() });
    }
    s.frames(2);
}

rdil_test!(PageDialogs, body_and_footer_take_clicks, {
    let mut s: Screen<PageDialogsTest> = Screen::new();
    s.settle(50);
    click_one_frame(&mut s, "#inFoot");
    s.settle(20);
    expect_compare!(s.prop("#proot", "footTaps"), "1");
    click_one_frame(&mut s, "#inBody");
    s.settle(20);
    expect_compare!(s.prop("#proot", "bodyTaps"), "1");
    s.tap("#inBody");
    s.settle(20);
    expect_compare!(s.prop("#proot", "bodyTaps"), "2");
});

rdil_test_main!();
