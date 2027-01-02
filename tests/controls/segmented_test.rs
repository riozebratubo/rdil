//! The two common controls no test reached before R20 (tools/inventory/controls_used.py):
//! SegmentedButton (a click on another segment chooses it and says `activated`; a click on
//! the chosen one says nothing) and DateRangePickerDialog (a DatePickerDialog in range mode
//! that opens). DIL has no test of either.
//!
//!   .\tests\rdil-test.ps1 -Suites rdil-test-controls/segmented_test

use rdil_test::screen::{Screen, ScreenOptions};
use rdil_test::{compare, rdil_test, rdil_test_main, verify};
use rdil_test_controls::style::segmented_probe::SegmentedProbe;

type S = Screen<SegmentedProbe>;

fn screen() -> S {
    let mut s: S = Screen::with(ScreenOptions { width: 600.0, height: 700.0, scale: 1.0, ..Default::default() });
    s.settle(20);
    s
}

/// A click on segment `i` (each 80 dp wide).
fn click_segment(s: &mut S, i: i32) {
    let r = s.rect("#seg");
    let (x, y) = (r.x + 80.0 * i as f32 + 40.0, r.y + r.h * 0.5);
    s.press(1, x, y);
    s.release(1, x, y);
    // (a segment has the style's StateLayer from the controls audit of 2027-01-01g: its
    // press ripples for a third of a second, as a Button's)
    s.settle(60);
}

rdil_test!(Segmented, a_click_chooses_a_segment, {
    let mut s = screen();
    compare!(s.chosen(), 0);
    let r = s.rect("#seg");
    verify!(r.w >= 239.0 && r.w <= 241.0); // three segments of 80
    click_segment(&mut s, 1);
    compare!(s.chosen(), 1);
    compare!(s.activations(), 1);
    compare!(s.last_activated(), 1);
    click_segment(&mut s, 1); // the chosen one: nothing said
    compare!(s.activations(), 1);
    click_segment(&mut s, 2);
    compare!(s.chosen(), 2);
    compare!(s.last_activated(), 2);
});

rdil_test!(Segmented, a_range_dialog_opens, {
    let mut s = screen();
    verify!(s.range_is_range());
    verify!(!s.range_opened());
    s.tap("#dates");
    s.settle(40);
    verify!(s.range_opened());
});

rdil_test_main!();
