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

rdil_test_main!();
