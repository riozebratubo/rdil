//! Screen::grab() and grab_of("#id"): a generated screen's last frame drawn through OpenGL
//! (DIL's dil/test/proof/t4). Needs the `grab` feature and a machine with OpenGL.
//!
//!   .\tests\rdil-test.ps1 -Suites rdil-test-proof/pictures -Features rdil-test-proof/grab

use rdil_test::grab::{Bitmap, prepare_grab_context};
use rdil_test::screen::Screen;
use rdil_test::{compare, rdil_test, rdil_test_main, skip, verify};
use rdil_test_proof::harness_selftest::HarnessSelftest;

fn at(b: &Bitmap, x: i32, y: i32) -> [u8; 4] {
    let i = ((y * b.w + x) * 4) as usize;
    [b.rgba[i], b.rgba[i + 1], b.rgba[i + 2], b.rgba[i + 3]]
}

rdil_test!(Pictures, a_screen_is_grabbed_whole_and_by_selector, {
    if !prepare_grab_context() {
        skip!("no OpenGL here");
    }
    rdil_test_proof::install_font();
    let mut s: Screen<HarnessSelftest> = Screen::new();
    s.settle(2000);
    let r = s.rect("#incButton");
    verify!(r.w > 0.0 && r.h > 0.0);

    let whole = s.grab();
    verify!(whole.ok());
    compare!((whole.w, whole.h), (1050, 2100)); // 400 x 800 dp at 2.625
    // the button's colour in its middle, nothing below everything
    compare!(at(&whole, (r.x + r.w * 0.5) as i32, (r.y + r.h * 0.5) as i32), [0x3a, 0x7b, 0xd5, 0xff]);
    compare!(at(&whole, 10, whole.h - 10), [0, 0, 0, 0]);

    let button = s.grab_of("#incButton");
    verify!(button.ok());
    compare!((button.w, button.h), (r.w.round() as i32, r.h.round() as i32));
    compare!(at(&button, 1, 1), [0x3a, 0x7b, 0xd5, 0xff]);
    compare!(at(&button, button.w - 2, button.h - 2), [0x3a, 0x7b, 0xd5, 0xff]);

    // the label's glyphs are drawn too: some pixel of it is not empty
    let label = s.grab_of("#label");
    verify!(label.ok());
    verify!(label.rgba.chunks(4).any(|p| p[3] != 0));
});

rdil_test_main!();
