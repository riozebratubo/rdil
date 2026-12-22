//! Controls review PASS 13 (2026-10-08): DIL's tests/regress/controls-1008/controls_1008_dtest.cpp
//! against screens/controls-1008-probe.dil. Each check states the expected behaviour.

use rdil_test::screen::{Screen, ScreenOptions};
use rdil_test::{expect2, expect_compare, rdil_test, rdil_test_main};
use rdil_test_controls::style::controls_1008_probe::ControlsProbe1008;
use rdil_ui::generated::NoUp;
use rdil_ui::keys::*;
use rdil_ui::{Ctx, Cx};

type P = ControlsProbe1008;
type S = Screen<P>;

fn screen() -> S {
    let mut s: S = Screen::with(ScreenOptions { width: 420.0, height: 900.0, scale: 1.0, ..Default::default() });
    expect2!(s.settle(2000), "the screen settles");
    s
}

fn call(s: &mut S, f: fn(&mut P, &mut Cx, &Ctx, &mut NoUp)) {
    s.call_with(|k, cx, c| f(k, cx, c, &mut NoUp));
}

/// Two quick taps at the middle of `sel` (x at `fx` of its width).
fn double_tap(s: &mut S, sel: &str, at_x: Option<f32>) {
    let r = s.rect(sel);
    let (cx, cy) = (at_x.map_or(r.x + r.w * 0.5, |dx| r.x + dx), r.y + r.h * 0.5);
    s.tap_at(cx, cy);
    s.frames(2);
    s.tap_at(cx, cy); // within the double-click window of the first
    s.frames(3);
}

// it counts a double click as ONE clicked and ONE doubleClicked.
rdil_test!(ControlsPass13, double_tap_with_listener_clicks_once, {
    let mut s = screen();
    double_tap(&mut s, "#db", None);
    expect_compare!(s.db_doubles(), 1);
    expect_compare!(s.db_clicks(), 1);
});

// ...and with nobody listening for doubleClicked, two quick taps are two clicks.
rdil_test!(ControlsPass13, double_tap_without_listener_is_two_clicks, {
    let mut s = screen();
    double_tap(&mut s, "#pb", None);
    expect_compare!(s.pb_clicks(), 2);
});

// The same rule on a delegate row.
rdil_test!(ControlsPass13, delegate_double_tap_clicks_once, {
    let mut s = screen();
    double_tap(&mut s, "#dr", None);
    expect_compare!(s.dr_doubles(), 1);
    expect_compare!(s.dr_clicks(), 1);
});

// A checkable's box turns over on BOTH releases, while clicked is still said once.
rdil_test!(ControlsPass13, checkable_double_tap_toggles_twice_clicks_once, {
    let mut s = screen();
    double_tap(&mut s, "#cb", Some(20.0)); // on the box's end of the row
    expect_compare!(s.cb_doubles(), 1);
    expect_compare!(s.cb_clicks(), 1);
    expect_compare!(s.cb_toggles(), 2);
    expect2!(!s.cb_on(), "the double tap left the box as it was");
});

// the keySearch: a typed letter makes current the next row starting with it, wrapping, and
// says activated each time.
rdil_test!(ControlsPass13, combo_typed_letter_walks_to_the_match, {
    let mut s = screen();
    call(&mut s, |k, cx, c, up| k.fn_focus_ks(cx, c, up));
    s.frames(3);
    s.key('T' as i32, 0, "t"); // from "one": the next t-row is "two"
    s.frames(3);
    expect_compare!(s.ks_index(), 1);
    expect_compare!(s.ks_acts(), 1);
    s.key('T' as i32, 0, "t"); // on round: "three"
    s.frames(3);
    expect_compare!(s.ks_index(), 2);
    s.key('O' as i32, 0, "o"); // wraps past "four" back to "one"
    s.frames(3);
    expect_compare!(s.ks_index(), 0);
    expect_compare!(s.ks_acts(), 3);
});

// the Slider holds itself pressed while an arrow key is down.
rdil_test!(ControlsPass13, slider_shows_pressed_while_a_key_steps_it, {
    let mut s = screen();
    call(&mut s, |k, cx, c, up| k.fn_focus_sl(cx, c, up));
    s.frames(3);
    expect2!(!s.sl_pressed(), "at rest it is not pressed");
    s.key_down(Key_Right, 0, "");
    s.frames(3);
    expect2!(s.sl_pressed(), "held Right shows pressed");
    expect2!(s.sl_value() > 0.55, format!("and stepped: {}", s.sl_value()));
    s.key_up(Key_Right, 0, "");
    s.frames(3);
    expect2!(!s.sl_pressed(), "the release lets it go");
});

// RangeSlider stood up: the start is the bottom end.
rdil_test!(ControlsPass13, vertical_range_slider_takes_a_press, {
    let mut s = screen();
    let r = s.rect("#vr");
    let cx = r.x + r.w * 0.5;
    s.tap_at(cx, r.y + r.h - 1.0); // the bottom: the first handle's end
    s.frames(3);
    expect2!(s.vr_first() < 0.05, format!("the first handle went to the bottom: {}", s.vr_first()));
    s.tap_at(cx, r.y + 1.0); // the top: the second handle's end
    s.frames(3);
    expect2!(s.vr_second() > 0.95, format!("the second handle went to the top: {}", s.vr_second()));
});

// the Menu: Space clicks the highlighted row, and the menu closes.
rdil_test!(ControlsPass13, menu_space_triggers_the_highlighted_row, {
    let mut s = screen();
    call(&mut s, |k, cx, c, up| k.fn_menu_open(cx, c, up));
    expect2!(s.settle(2000), "the open settles");
    expect2!(s.mn_up(), "the menu is up");
    s.key(Key_Down, 0, ""); // highlight the first row
    s.frames(3);
    s.key_down(Key_Space, 0, "");
    s.frames(2);
    s.key_up(Key_Space, 0, "");
    s.frames(3);
    expect_compare!(s.mn_hits(), 1);
    expect2!(!s.mn_up(), "picking the row closed the menu");
});

rdil_test_main!();
