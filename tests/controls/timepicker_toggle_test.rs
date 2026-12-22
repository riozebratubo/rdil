//! TimePicker dial <-> keyboard toggle (2026-10-21, an app's alarm editor): after dial ->
//! keyboard -> dial, the dial was drawn under the days row -- DIL's
//! tests/regress/timepicker-toggle-1021/timepicker_toggle_dtest.cpp against
//! screens/timepicker-toggle.dil.

use rdil_test::screen::{Screen, ScreenOptions};
use rdil_test::{expect2, rdil_test, rdil_test_main};
use rdil_test_controls::style::timepicker_toggle::TimePickerToggle;

type S = Screen<TimePickerToggle>;

fn opts() -> ScreenOptions {
    ScreenOptions { width: 420.0, height: 900.0, scale: 1.0, dt: 1.0 / 60.0, ..Default::default() }
}

/// What follows the picker starts below its bottom, every time.
fn check_order(s: &mut S, when: &str) {
    let (p, t, d) = (s.rect("#picker"), s.rect("#toggle"), s.rect("#days"));
    expect2!(t.y >= p.y + p.h - 0.5, format!("{when}: the toggle row at y {} starts above the picker's bottom {} (picker {p:?})", t.y, p.y + p.h));
    expect2!(d.y >= t.y + t.h - 0.5, format!("{when}: the days row at y {} starts above the toggle's bottom {}", d.y, t.y + t.h));
}

fn flip(s: &mut S, n: &str) {
    s.tap("#toggle");
    expect2!(s.settle(2000), format!("settles after the {n} toggle"));
}

rdil_test!(TimePickerToggle, dial_keyboard_dial_moves_what_follows, {
    let mut s: S = Screen::with(opts());
    expect2!(s.settle(2000), "the screen settles");
    check_order(&mut s, "dial");
    let dial_h = s.rect("#picker").h;
    flip(&mut s, "first");
    check_order(&mut s, "keyboard");
    expect2!(s.rect("#picker").h < dial_h, format!("the keyboard picker is shorter than the dial one ({} vs {dial_h})", s.rect("#picker").h));
    flip(&mut s, "second");
    check_order(&mut s, "dial again");
    expect2!(s.rect("#picker").h > dial_h - 0.5, format!("back on the dial, the picker is as tall as at first ({} vs {dial_h})", s.rect("#picker").h));
    // And a third and fourth time, as a person flips back and forth.
    flip(&mut s, "third");
    flip(&mut s, "fourth");
    check_order(&mut s, "dial x2");
});

// The tapped flips with incremental layout off: a whole-tree pass every frame.
rdil_test!(TimePickerToggle, tapped_flips_full_layout, {
    let mut s: S = Screen::with_setup(opts(), |cx| cx.tree.set_incremental_layout(false));
    expect2!(s.settle(2000), "the screen settles");
    let dial_h = s.rect("#picker").h;
    flip(&mut s, "first");
    flip(&mut s, "second");
    check_order(&mut s, "full: dial again");
    expect2!(s.rect("#picker").h > dial_h - 0.5, format!("full layout: back on the dial, the picker is as tall as at first ({} vs {dial_h})", s.rect("#picker").h));
});

// The same flips written from outside (no tap), as an app's own button does.
rdil_test!(TimePickerToggle, dial_keyboard_dial_written, {
    let mut s: S = Screen::with(opts());
    expect2!(s.settle(2000), "the screen settles");
    s.call_with(|k, cx, c| k.set_im(cx, c, "keyboard".into()));
    expect2!(s.settle(2000), "settles on keyboard");
    check_order(&mut s, "written keyboard");
    s.call_with(|k, cx, c| k.set_im(cx, c, "dial".into()));
    expect2!(s.settle(2000), "settles on dial");
    check_order(&mut s, "written dial");
});

rdil_test_main!();
