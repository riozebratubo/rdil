//! The checkables behave (DIL's
//! tests/controls-core/checkables_1111_probe_dtest.cpp), against
//! screens/checkables-1111-probe.dil: a ButtonGroup's checkState written, a RadioButton
//! outside any set, a tristate CheckBox in an exclusive group. Each expectation is what the reference
//! 6.12 did in the comparison of 2026-11-11c.

use rdil_test::screen::{Screen, ScreenOptions};
use rdil_test::{expect_compare, rdil_test, rdil_test_main};
use rdil_test_controls::style::checkables_1111_probe::{Chk1111Clicks, Chk1111Group};
use rdil_ui::generated::NoUp;
use rdil_ui::{Component, Ctx, Cx};

fn screen<T: Component>() -> Screen<T> {
    rdil_test_controls::install_font();
    Screen::with(ScreenOptions { width: 300.0, height: 300.0, scale: 1.0, ..Default::default() })
}

type GroupFn = fn(&mut Chk1111Group, &mut Cx, &Ctx, &mut NoUp);

fn run(s: &mut Screen<Chk1111Group>, f: GroupFn) {
    s.call_with(|k, cx, c| f(k, cx, c, &mut NoUp));
    s.frames(4);
}

rdil_test!(Chk1111, a_groups_check_state_written, {
    let mut s = screen::<Chk1111Group>();
    s.frames(4);
    expect_compare!(s.one_state(), 1);
    expect_compare!(s.many_state(), 1);
    // Checked cannot be, of a group that holds one at a time: nothing changes, and the
    // property still says what the controls do.
    run(&mut s, |k, cx, c, up| k.fn_fill_one(cx, c, up));
    expect_compare!(s.a_on(), true);
    expect_compare!(s.one_state(), 1); // 2: the number written, kept
    // Unchecked turns its checked control off.
    run(&mut s, |k, cx, c, up| k.fn_clear_one(cx, c, up));
    expect_compare!(s.a_on(), false); // true: an exclusive group took no write at all
    expect_compare!(s.one_state(), 0);
    run(&mut s, |k, cx, c, up| k.fn_check_a(cx, c, up));
    expect_compare!(s.one_state(), 1); // 0: left at the 0 written while a was still on
    // A group that is not exclusive: partial changes nothing, the others all.
    run(&mut s, |k, cx, c, up| k.fn_part_many(cx, c, up));
    expect_compare!(s.c_on(), true);
    expect_compare!(s.d_on(), false);
    expect_compare!(s.many_state(), 1);
    run(&mut s, |k, cx, c, up| k.fn_fill_many(cx, c, up));
    expect_compare!(s.d_on(), true);
    expect_compare!(s.many_state(), 2);
    run(&mut s, |k, cx, c, up| k.fn_part_many(cx, c, up));
    expect_compare!(s.many_state(), 2); // 1: the number written, over two checked controls
    run(&mut s, |k, cx, c, up| k.fn_clear_many(cx, c, up));
    expect_compare!(s.c_on(), false);
    expect_compare!(s.many_state(), 0);
});

rdil_test!(Chk1111, a_click_on_what_no_set_holds, {
    let mut s = screen::<Chk1111Clicks>();
    s.frames(4);
    // Outside any set, a radio button is a checkable button.
    s.tap("#free");
    s.frames(4);
    expect_compare!(s.free_on(), false); // true: no click turned a RadioButton off
    s.tap("#free");
    s.frames(4);
    expect_compare!(s.free_on(), true);
    // One of a set stays on.
    s.tap("#r1");
    s.frames(4);
    expect_compare!(s.r1_on(), true);
    // A tristate box goes round its states in an exclusive group too...
    expect_compare!(s.tri_state(), 2);
    s.tap("#tri");
    s.frames(4);
    expect_compare!(s.tri_state(), 0); // 2: held on, as a plain box of the group is
    s.tap("#tri");
    s.frames(4);
    expect_compare!(s.tri_state(), 1);
    // ...while a plain one, once checked, stays.
    s.tap("#plain");
    s.frames(4);
    expect_compare!(s.plain_on(), true);
    s.tap("#plain");
    s.frames(4);
    expect_compare!(s.plain_on(), true);
});

rdil_test_main!();
