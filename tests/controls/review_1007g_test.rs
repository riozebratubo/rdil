//! Controls review PASS 12 (2026-10-07): DIL's tests/regress/controls-1007g/controls_1007g_dtest.cpp
//! against screens/controls-1007g-probe.dil. The menu-row case looks at pictures
//! (`--features grab`).

use rdil_test::screen::{Screen, ScreenOptions};
use rdil_test::{expect2, expect_compare, expect_near, rdil_test, rdil_test_main};
use rdil_test_controls::style::controls_1007g_probe::ControlsProbe1007g;

type S = Screen<ControlsProbe1007g>;

fn screen() -> S {
    let mut s: S = Screen::with(ScreenOptions { width: 420.0, height: 900.0, scale: 1.0, ..Default::default() });
    expect2!(s.settle(2000), "the screen settles");
    s
}

// A radio-style menu row set: tapping the checked row keeps it, and when another row takes
// the check, the first row's box unchecks WITH its item.
#[cfg(feature = "grab")]
rdil_test!(ControlsPass12, exclusive_menu_row_box_follows_the_item, {
    use rdil_test::grab::Bitmap;
    /// The biggest RGB difference between two same-sized blocks of one bitmap.
    fn block_diff(bm: &Bitmap, ax: i32, ay: i32, bx: i32, by: i32, w: i32, h: i32) -> i32 {
        let mut d = 0;
        for y in 0..h {
            for x in 0..w {
                let (i, j) = ((((ay + y) * bm.w + ax + x) * 4) as usize, (((by + y) * bm.w + bx + x) * 4) as usize);
                for k in 0..3 {
                    d = d.max((i32::from(bm.rgba[i + k]) - i32::from(bm.rgba[j + k])).abs());
                }
            }
        }
        d
    }
    let mut s = screen();
    expect2!(s.a_on(), "A starts checked");
    expect2!(!s.b_on(), "B starts unchecked");
    // Where each row's box is drawn: the trailing ~48 dp, centred on the row.
    let (ra, rc) = (s.rect("#miA"), s.rect("#miC"));
    let (bw, bh) = (44, 36);
    let (ax, ay) = ((ra.x + ra.w) as i32 - 52, (ra.y + ra.h * 0.5) as i32 - bh / 2);
    let (cx, cy) = ((rc.x + rc.w) as i32 - 52, (rc.y + rc.h * 0.5) as i32 - bh / 2);
    let t0 = s.grab();
    expect2!(t0.ok(), "the screen grabs");
    let d0 = block_diff(&t0, ax, ay, cx, cy, bw, bh);
    expect2!(d0 > 40, format!("sanity: a checked box reads different from an unchecked one (diff {d0})"));
    s.tap("#miA");
    s.frames(10);
    expect2!(s.a_on(), "tapping the checked row of an exclusive set leaves it checked");
    let d1 = block_diff(&s.grab(), ax, ay, cx, cy, bw, bh);
    expect2!(d1 > 40, format!("...and its box is still drawn checked (diff {d1})"));
    s.tap("#miB");
    s.frames(10);
    expect2!(s.b_on(), "B took the check");
    expect2!(!s.a_on(), "...and A's item unchecked (the exclusive set)");
    let d2 = block_diff(&s.grab(), ax, ay, cx, cy, bw, bh);
    expect2!(d2 <= 12, format!("A's box is drawn unchecked, like C's (diff {d2}; a big one is the stale check mark)"));
});

// the interactive PageIndicator answers a press with the NEAREST dot.
rdil_test!(ControlsPass12, page_indicator_press_takes_the_nearest_dot, {
    let mut s = screen();
    s.tap_at(10.0 + 50.0, 260.0 + 10.0); // dot 2's centre (local x 50)
    s.frames(3);
    expect_compare!(s.pgi_at(), 2);
    // The right half of the gap between dot 0 and dot 1: the nearest dot is 1.
    s.tap_at(10.0 + 23.0, 260.0 + 10.0);
    s.frames(3);
    expect_compare!(s.pgi_at(), 1);
});

// the interactive PageIndicator commits on the RELEASE, and an ungrab commits nothing.
rdil_test!(ControlsPass12, page_indicator_canceled_press_changes_nothing, {
    let mut s = screen();
    expect_compare!(s.pgi_at(), 0);
    s.press(1, 10.0 + 70.0, 260.0 + 10.0); // over dot 3
    s.frames(2);
    s.cancel_input(); // a list stole the gesture
    s.frames(2);
    expect_compare!(s.pgi_at(), 0);
});

// AbstractButton un-presses while the pointer is dragged off it, presses again when it
// comes back; a release outside clicks nothing.
rdil_test!(ControlsPass12, dragged_off_a_button_unpresses_it, {
    let mut s = screen();
    let b = s.rect("#pb");
    let (cx, cy) = (b.x + b.w * 0.5, b.y + b.h * 0.5);
    s.press(1, cx, cy);
    s.frames(2);
    expect2!(s.pb_down(), "pressed on the button shows pressed");
    s.pointer_move(1, cx, cy + 120.0);
    s.frames(2);
    expect2!(!s.pb_down(), "dragged off, the button lets the pressed look go (the contains(point))");
    s.pointer_move(1, cx, cy);
    s.frames(2);
    expect2!(s.pb_down(), "back on it, it presses again");
    s.pointer_move(1, cx, cy + 120.0);
    s.release(1, cx, cy + 120.0);
    s.frames(2);
    expect_compare!(s.pb_clicks(), 0); // a release outside is no click
});

// it stops press-and-hold once the point has moved further than the drag threshold.
rdil_test!(ControlsPass12, a_wandering_press_does_not_hold, {
    let mut s = screen();
    let r = s.rect("#hrow");
    let (cx, cy) = (r.x + r.w * 0.5, r.y + r.h * 0.5);
    s.press(1, cx, cy);
    for _ in 0..16 {
        s.advance(100);
    }
    s.release(1, cx, cy);
    s.frames(2);
    expect_compare!(s.row_holds(), 1);
    expect_compare!(s.row_clicks(), 0);
    s.press(1, cx - 12.0, cy);
    s.frames(2);
    s.pointer_move(1, cx + 12.0, cy); // 24 dp sideways, still well inside
    for _ in 0..16 {
        s.advance(100);
    }
    s.release(1, cx + 12.0, cy);
    s.frames(2);
    expect_compare!(s.row_holds(), 1); // still the one from the still press
});

// A TabButton is an AbstractButton: released(), clicked(), and a heard hold is no pick.
rdil_test!(ControlsPass12, tab_button_says_what_abstract_button_says, {
    let mut s = screen();
    expect_compare!(s.tbar_at(), 0);
    s.tap("#tb2");
    s.frames(3);
    expect_compare!(s.tb2_clicks(), 1);
    expect_compare!(s.tb2_releases(), 1);
    expect_compare!(s.tbar_at(), 1);
    s.long_press("#tb1", 1600);
    s.frames(3);
    expect_compare!(s.tb1_holds(), 1);
    expect_compare!(s.tb1_clicks(), 0);
    expect_compare!(s.tbar_at(), 1);
});

// Dial.wrap: a drag through the gap at the bottom carries the dial round its ends. Its
// travel is -140..140: (82,88) is the +140 end, (18,88) the -140 one (DIL's case aimed
// at the old -135..135 and was updated with this port).
rdil_test!(ControlsPass12, dial_wrap_goes_round_the_ends, {
    let mut s = screen();
    s.press(1, 10.0 + 75.0, 580.0 + 72.0);
    s.pointer_move(1, 10.0 + 82.0, 580.0 + 88.0); // the top end: value 1
    s.frames(2);
    expect_near!(s.dw_value() as f32, 1.0, 0.01);
    s.pointer_move(1, 10.0 + 18.0, 580.0 + 88.0); // across the gap to the bottom end
    s.frames(2);
    expect_near!(s.dw_value() as f32, 0.0, 0.01);
    expect_compare!(s.dw_wraps(), 1);
    expect_compare!(s.dw_dir(), 0); // Dial.Clockwise
    s.release(1, 10.0 + 18.0, 580.0 + 88.0);
    s.frames(2);
    expect_near!(s.dw_value() as f32, 0.0, 0.01);
});

// Dial.Horizontal: a press alone moves nothing, and the position follows the drag over
// twice the width.
rdil_test!(ControlsPass12, dial_horizontal_drags_relative, {
    let mut s = screen();
    s.press(1, 180.0 + 50.0, 580.0 + 50.0); // dead centre
    s.frames(2);
    expect_near!(s.dh_value() as f32, 0.5, 0.001); // no jump on the press
    s.pointer_move(1, 180.0 + 100.0, 580.0 + 50.0); // 50 dp right of the press
    s.frames(2);
    expect_near!(s.dh_value() as f32, 0.75, 0.01); // 0.5 + 50/(2*100)
    s.release(1, 180.0 + 100.0, 580.0 + 50.0);
    s.frames(2);
    expect_near!(s.dh_value() as f32, 0.75, 0.01);
});

rdil_test_main!();
