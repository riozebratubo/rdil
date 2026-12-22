//! A TapHandler's passive grab and what takes the press under it (2026-10-06): DIL's
//! tests/regress/tap-passive/tap_passive_dtest.cpp against screens/tap-passive.dil.

use rdil_test::screen::{Screen, ScreenOptions};
use rdil_test::{expect2, expect_compare, rdil_test, rdil_test_main};
use rdil_test_controls::style::tap_passive::TapPassive;

type S = Screen<TapPassive>;

fn screen() -> S {
    let mut s: S = Screen::with(ScreenOptions { width: 400.0, height: 800.0, scale: 1.0, ..Default::default() });
    expect2!(s.settle(2000), "the screen settles");
    s
}

// The calculator's Clear bug: a tap over a backdrop that takes the press. Both hear it.
rdil_test!(TapPassive, default_tap_over_a_taker_still_taps, {
    let mut s = screen();
    s.tap("#tapA");
    expect_compare!(s.a(), 1);
    expect_compare!((*s).back(), 1);
});

// An exclusive policy takes the press for itself: the backdrop hears nothing.
rdil_test!(TapPassive, exclusive_policy_takes_the_press, {
    let mut s = screen();
    s.tap("#tapB");
    expect_compare!(s.b(), 1);
    expect_compare!((*s).back(), 0);
});

// onClicked claims the press, so it is the top item's alone.
rdil_test!(TapPassive, on_clicked_is_the_top_items_alone, {
    let mut s = screen();
    s.tap("#tapC");
    expect_compare!(s.c(), 1);
    expect_compare!((*s).back(), 0);
});

// A press on a list still coasting stops it and taps nothing.
rdil_test!(TapPassive, a_press_on_a_coasting_list_taps_nothing, {
    let mut s = screen();
    s.tap_at(200.0, 500.0); // a row tapped at rest taps
    expect_compare!(s.rows(), 1);
    s.swipe_at(200.0, 680.0, 0.0, -300.0, 80); // a quick throw upwards
    s.frames(3); // still coasting
    s.tap_at(200.0, 500.0);
    expect_compare!(s.rows(), 1);
});

rdil_test_main!();
