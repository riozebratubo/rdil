//! Controls review PASS 11 (2026-10-07): DIL's tests/regress/controls-1007f/controls_1007f_dtest.cpp
//! against screens/controls-1007f-probe.dil. The keyboard ripple case looks at pictures
//! (`--features grab`).

use rdil_test::screen::{Screen, ScreenOptions};
use rdil_test::{expect2, expect_compare, rdil_test, rdil_test_main};
use rdil_test_controls::style::controls_1007f_probe::ControlsProbe1007f;
use rdil_ui::generated::NoUp;
use rdil_ui::keys::*;
use rdil_ui::{Ctx, Cx};

type P = ControlsProbe1007f;
type S = Screen<P>;

fn screen() -> S {
    let mut s: S = Screen::with(ScreenOptions { width: 420.0, height: 900.0, scale: 1.0, ..Default::default() });
    expect2!(s.settle(2000), "the screen settles");
    s
}

fn call(s: &mut S, f: fn(&mut P, &mut Cx, &Ctx, &mut NoUp)) {
    s.call_with(|k, cx, c| f(k, cx, c, &mut NoUp));
}

// the keyReleaseEvent asks `pressed`: a Space release whose press the button never saw does
// nothing; press-then-release still clicks once.
rdil_test!(ControlsPass11, space_release_without_its_press_does_not_click, {
    let mut s = screen();
    call(&mut s, |k, cx, c, up| k.fn_focus_a(cx, c, up));
    s.frames(3);
    s.key_up(Key_Space, 0, " "); // a release out of nowhere
    s.frames(3);
    expect_compare!(s.a_clicks(), 0);
    s.key_down(Key_Space, 0, " ");
    s.frames(3);
    s.key_up(Key_Space, 0, " ");
    s.frames(3);
    expect_compare!(s.a_clicks(), 1);
});

// Focus moved while Space is held: the release clicks nothing anywhere.
rdil_test!(ControlsPass11, focus_moved_mid_hold_clicks_nothing, {
    let mut s = screen();
    call(&mut s, |k, cx, c, up| k.fn_focus_a(cx, c, up));
    s.frames(3);
    s.key_down(Key_Space, 0, " ");
    s.frames(3);
    call(&mut s, |k, cx, c, up| k.fn_focus_b(cx, c, up)); // focus moves mid-hold
    s.frames(3);
    s.key_up(Key_Space, 0, " ");
    s.frames(3);
    expect_compare!(s.a_clicks(), 0);
    expect_compare!(s.b_clicks(), 0);
});

// the keyPressEvent sets pressPoint to the middle: a Space press's ripple grows from there.
#[cfg(feature = "grab")]
rdil_test!(ControlsPass11, keyboard_ripple_grows_from_the_middle, {
    let mut s = screen();
    call(&mut s, |k, cx, c, up| k.fn_focus_rip(cx, c, up));
    s.frames(3); // the focus veil is up before the first grab
    let b = s.rect("#krip");
    let before = s.grab();
    expect2!(before.ok(), "the screen grabs");
    s.key_down(Key_Space, 0, " ");
    s.frames(6); // the wave is ~23 px out from a centred origin
    let during = s.grab();
    expect2!(during.ok(), "the pressed screen grabs");
    s.key_up(Key_Space, 0, " ");
    s.frames(40);
    let diff = |x: i32, y: i32| {
        let i = ((y * before.w + x) * 4) as usize;
        (0..3).map(|k| (i32::from(before.rgba[i + k]) - i32::from(during.rgba[i + k])).abs()).max().unwrap_or(0)
    };
    let (cx, cy) = ((b.x + b.w * 0.5) as i32, (b.y + b.h * 0.5) as i32);
    let (dl, dr, du, dd) = (diff(cx - 10, cy), diff(cx + 10, cy), diff(cx, cy - 8), diff(cx, cy + 8));
    expect2!((dl - dr).abs() <= 2, format!("pixels 10 dp left and right of the middle changed alike: left {dl}, right {dr}"));
    expect2!((du - dd).abs() <= 2, format!("pixels 8 dp above and below the middle changed alike: above {du}, below {dd}"));
});

// A ComboBox open with nothing highlighted: Up does nothing, Down highlights row 0; Home and
// End go to the first and the last row.
rdil_test!(ControlsPass11, combo_up_from_no_highlight_does_nothing, {
    let mut s = screen();
    call(&mut s, |k, cx, c, up| k.fn_combo_open(cx, c, up));
    expect2!(s.settle(2000), "the list settles");
    expect2!(s.cup_open(), "the list is open");
    expect_compare!(s.cup_lit(), -1);
    for (key, want) in [(Key_Up, -1), (Key_Down, 0), (Key_End, 3), (Key_Home, 0)] {
        s.key(key, 0, "");
        s.frames(3);
        expect_compare!(s.cup_lit(), want);
    }
});

// A tapped Switch's thumb slides to its end: right after the tap it is on its way.
rdil_test!(ControlsPass11, switch_tap_slides_the_thumb, {
    let mut s = screen();
    let r = s.rect("#swt");
    s.tap_at(r.x + 20.0, r.y + r.h * 0.5); // the indicator's end of the row
    expect2!(s.swt_on(), "the tap toggles it on");
    expect2!(s.swt_pos() > 0.0 && s.swt_pos() < 1.0, format!("its position is on its way: {}", s.swt_pos()));
    s.frames(20);
    expect2!(s.swt_pos() > 0.99, format!("and arrives: {}", s.swt_pos()));
});

// ItemDelegate: a tap says released() then clicked(), and a double says doubleClicked().
rdil_test!(ControlsPass11, item_delegate_says_released_and_double_clicked, {
    let mut s = screen();
    let r = s.rect("#row");
    let (cx, cy) = (r.x + r.w * 0.5, r.y + r.h * 0.5);
    s.tap_at(cx, cy);
    s.frames(3);
    expect_compare!(s.row_clicks(), 1);
    expect_compare!(s.row_releases(), 1);
    s.tap_at(cx, cy); // within the double-click window of the first
    s.frames(3);
    expect_compare!(s.row_doubles(), 1);
    expect_compare!(s.row_releases(), 2);
});

// CheckDelegate and SwipeDelegate, the same released() on a tap.
rdil_test!(ControlsPass11, other_delegates_say_released, {
    let mut s = screen();
    let cd = s.rect("#cdRow");
    s.tap_at(cd.x + cd.w * 0.5, cd.y + cd.h * 0.5);
    s.frames(3);
    expect_compare!(s.cd_releases(), 1);
    let sd = s.rect("#sdRow");
    s.tap_at(sd.x + sd.w * 0.5, sd.y + sd.h * 0.5);
    s.frames(3);
    expect_compare!(s.sd_clicks(), 1);
    expect_compare!(s.sd_releases(), 1);
});

rdil_test_main!();
