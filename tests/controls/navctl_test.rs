//! ComboBox, Menu and TabButton behave (DIL's
//! tests/controls-core/navctl_1111_probe_dtest.cpp), against
//! screens/navctl-1111-probe.dil. Each expectation is what is expected in the comparisons of
//! 2026-11-11f and 2026-11-12.

use rdil_test::screen::{Screen, ScreenOptions};
use rdil_test::{expect_compare, rdil_test, rdil_test_main};
use rdil_test_controls::style::navctl_1111_probe::{Nav1111Combo, Nav1111Menu, Nav1112Tabs};
use rdil_ui::generated::NoUp;
use rdil_ui::keys::*;
use rdil_ui::{Component, Ctx, Cx};

fn screen<T: Component>() -> Screen<T> {
    rdil_test_controls::install_font();
    Screen::with(ScreenOptions { width: 400.0, height: 500.0, scale: 1.0, ..Default::default() })
}

fn run<T: Component>(s: &mut Screen<T>, f: impl FnOnce(&mut T, &mut Cx, &Ctx)) {
    s.call_with(f);
    s.frames(4);
}

fn key<T: Component>(s: &mut Screen<T>, code: i32, text: &str) {
    s.key(code, 0, text);
    s.frames(4);
}

type P = Nav1111Combo;

rdil_test!(Nav1111, space_on_the_open_list_takes_the_highlighted_row, {
    let mut s = screen::<P>();
    s.frames(4);
    run(&mut s, |k, cx, c| k.fn_focus_cb(cx, c, &mut NoUp));
    key(&mut s, Key_Space, "");
    expect_compare!(s.cb_open(), true);
    key(&mut s, Key_Down, "");
    expect_compare!(s.cb_lit(), 1);
    key(&mut s, Key_Space, "");
    expect_compare!(s.cb_open(), false);
    expect_compare!(s.cb_index(), 1); // 0: Space only closed the list
    expect_compare!(s.log(), "a1 ");
});

rdil_test!(Nav1111, a_key_that_lands_on_the_current_row_is_no_pick, {
    let mut s = screen::<P>();
    s.frames(4);
    run(&mut s, |k, cx, c| k.fn_focus_cb(cx, c, &mut NoUp));
    key(&mut s, Key_Home, "");
    expect_compare!(s.log(), ""); // "a0 ": the row it was on, said again
    key(&mut s, Key_End, "");
    expect_compare!(s.log(), "a2 ");
    key(&mut s, Key_End, "");
    expect_compare!(s.log(), "a2 ");
    // The only row starting with c is the one it is on.
    key(&mut s, 'C' as i32, "c");
    expect_compare!(s.cb_index(), 2);
    expect_compare!(s.log(), "a2 ");
    key(&mut s, 'B' as i32, "b");
    expect_compare!(s.log(), "a2 a1 ");
});

rdil_test!(Nav1111, open_on_an_open_list_leaves_the_highlight, {
    let mut s = screen::<P>();
    s.frames(4);
    run(&mut s, |k, cx, c| k.fn_focus_cb(cx, c, &mut NoUp));
    run(&mut s, |k, cx, c| k.fn_open_cb(cx, c, &mut NoUp));
    key(&mut s, Key_Down, "");
    key(&mut s, Key_Down, "");
    expect_compare!(s.cb_lit(), 2);
    run(&mut s, |k, cx, c| k.fn_open_cb(cx, c, &mut NoUp));
    expect_compare!(s.cb_open(), true);
    expect_compare!(s.cb_lit(), 2); // 0: back on the current row
});

rdil_test!(Nav1111, an_editable_box_reached_by_tab_takes_the_typing, {
    let mut s = screen::<P>();
    s.frames(4);
    run(&mut s, |k, cx, c| k.fn_focus_cb(cx, c, &mut NoUp));
    key(&mut s, Key_Tab, "");
    key(&mut s, 'X' as i32, "x");
    expect_compare!(s.ed_text(), "Applex"); // "Apple": the box had the focus, not its field
    key(&mut s, Key_Return, "");
    expect_compare!(s.log(), "acc ");
    expect_compare!(s.ed_index(), -1);
});

rdil_test!(Nav1111, a_row_taken_from_an_editable_boxs_list_is_shown, {
    let mut s = screen::<P>();
    s.frames(4);
    run(&mut s, |k, cx, c| k.fn_focus_cb(cx, c, &mut NoUp));
    key(&mut s, Key_Tab, "");
    run(&mut s, |k, cx, c| k.fn_type_ed(cx, c, &mut NoUp, "zzz".to_string()));
    run(&mut s, |k, cx, c| k.fn_open_ed(cx, c, &mut NoUp));
    expect_compare!(s.ed_open(), true);
    key(&mut s, Key_Return, "");
    expect_compare!(s.ed_open(), false);
    expect_compare!(s.ed_index(), 0);
    expect_compare!(s.ed_text(), "Apple"); // "zzz": the row was current already
});

rdil_test!(Nav1111, open_on_an_open_menu_leaves_its_row, {
    let mut s = screen::<Nav1111Menu>();
    s.frames(4);
    run(&mut s, |k, cx, c| k.fn_open_m(cx, c, &mut NoUp));
    expect_compare!(s.up(), true);
    key(&mut s, Key_Down, "");
    key(&mut s, Key_Down, "");
    expect_compare!(s.cur(), 1);
    run(&mut s, |k, cx, c| k.fn_open_m(cx, c, &mut NoUp));
    expect_compare!(s.up(), true);
    expect_compare!(s.cur(), 1); // -1: no row
});

rdil_test!(Nav1111, checking_a_tab_moves_its_bar, {
    let mut s = screen::<Nav1112Tabs>();
    s.frames(4);
    expect_compare!(s.at(), 0);
    expect_compare!(s.c0(), true);
    s.call_with(|k, cx, c| k.fn_check(cx, c, &mut NoUp, 2));
    s.frames(3);
    expect_compare!(s.at(), 2); // 0: only the tab was checked
    expect_compare!(s.c2(), true);
    expect_compare!(s.c0(), false);
    // The bar moving on unchecks it again, and checking the tab the bar is already on
    // changes nothing.
    s.call_with(|k, cx, c| k.fn_go(cx, c, &mut NoUp, 1));
    s.frames(3);
    expect_compare!(s.at(), 1);
    expect_compare!(s.c1(), true);
    expect_compare!(s.c2(), false);
    s.call_with(|k, cx, c| k.fn_check(cx, c, &mut NoUp, 1));
    s.frames(3);
    expect_compare!(s.at(), 1);
    expect_compare!(s.c1(), true);
});

rdil_test_main!();
