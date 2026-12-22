//! A ComboBox's open list still says which row is current while the highlight is on another
//! (2026-11-22): DIL's tests/regress/combo-current-1122/combo_current_dtest.cpp against
//! screens/combo-current-probe.dil. DIL's driver also grabs the two looks for its shots/
//! folder (a look, not a check); here the logic only -- the pictures are the screen-parity
//! tool's.

use rdil_test::screen::{Screen, ScreenOptions};
use rdil_test::{expect_compare, rdil_test, rdil_test_main};
use rdil_test_controls::style::combo_current_probe::ComboCurrentProbe;
use rdil_ui::generated::NoUp;
use rdil_ui::{Ctx, Cx};

type P = ComboCurrentProbe;
type S = Screen<P>;

fn run(s: &mut S, f: fn(&mut P, &mut Cx, &Ctx, &mut NoUp)) {
    s.call_with(|k, cx, c| f(k, cx, c, &mut NoUp));
    s.frames(30);
}

rdil_test!(ComboCurrent1122, current_row_marked_while_another_is_lit, {
    let mut s: S = Screen::with(ScreenOptions { width: 320.0, height: 360.0, scale: 1.0, ..Default::default() });
    s.frames(4);
    run(&mut s, |k, cx, c, up| k.fn_open_it(cx, c, up));
    expect_compare!(s.is_open(), true);
    expect_compare!(s.lit(), 1);
    run(&mut s, |k, cx, c, up| k.fn_lit_two_down(cx, c, up));
    expect_compare!(s.lit(), 3);
});

// Rows given by `delegate:` move the highlight under the pointer as the box's own do
// (2026-12-22: only the default row did, so hovering lit nothing).
rdil_test!(ComboCurrent1122, pointer_moves_the_highlight_over_own_rows, {
    let mut s: S = Screen::with(ScreenOptions { width: 320.0, height: 360.0, scale: 1.0, ..Default::default() });
    s.frames(4);
    run(&mut s, |k, cx, c, up| k.fn_open_own(cx, c, up));
    expect_compare!(s.own_open(), true);
    expect_compare!(s.own_lit(), 1);
    let mut moved = 0;
    for step in 0..45 {
        let before = s.over();
        s.hover(100.0, 4.0 + 8.0 * step as f32);
        s.frames(2);
        if s.over() == before {
            continue;
        }
        moved += 1;
        expect_compare!(s.own_lit(), s.over());
    }
    expect_compare!(moved >= 3, true);
});

rdil_test_main!();
