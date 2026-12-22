//! Controls review PASS 5 (2026-10-06): DIL's tests/regress/controls-1006b/controls_1006b_dtest.cpp
//! against screens/controls-1006b-probe.dil. Each check states the expected behaviour.

use rdil_test::screen::{Screen, ScreenOptions};
use rdil_test::{expect2, expect_compare, rdil_test, rdil_test_main};
use rdil_test_controls::style::controls_1006b_probe::ControlsProbe1006b;
use rdil_ui::generated::NoUp;
use rdil_ui::keys::*;
use rdil_ui::{Ctx, Cx, ItemId, Rect};

type P = ControlsProbe1006b;
type S = Screen<P>;

fn screen() -> S {
    let mut s: S = Screen::with(ScreenOptions { width: 420.0, height: 900.0, scale: 1.0, ..Default::default() });
    expect2!(s.settle(2000), "the screen settles");
    s
}

fn cx_(r: Rect) -> f32 {
    r.x + r.w * 0.5
}

fn rs(r: Rect) -> String {
    format!("({},{} {}x{})", r.x, r.y, r.w, r.h)
}

fn call(s: &mut S, f: fn(&mut P, &mut Cx, &Ctx, &mut NoUp)) {
    s.call_with(|k, cx, c| f(k, cx, c, &mut NoUp));
}

fn settles(s: &mut S, what: &str) {
    expect2!(s.settle(2000), what);
}

/// The bar's underline: a thin, visible child of the bar.
fn underline_of(cx: &Cx, bar: Option<ItemId>) -> Option<Rect> {
    let bar = bar?;
    (0..).map_while(|i| cx.tree.child_at(bar, i)).find_map(|k| {
        let f = cx.tree.frame(k);
        (cx.tree.get(k).is_some_and(|n| n.visible) && f.h > 0.0 && f.h <= 4.0 && f.w > 0.0).then_some(f)
    })
}

// TabBar lays out its visible tabs: a hidden tab does not shift or shrink the underline.
rdil_test!(ControlsPass5, tab_bar_hidden_tab_underline, {
    let mut s = screen();
    let t2 = s.rect("#h2");
    let bar = s.find("#hbar").item();
    let under = underline_of(s.cx(), bar);
    expect2!(under.is_some(), "the underline was found");
    let u = under.unwrap_or_default();
    expect2!((cx_(u) - cx_(t2)).abs() < 2.0 && (u.w - t2.w).abs() < 2.0, format!("the underline is under tab 2 {}, got {}", rs(t2), rs(u)));
});

// currentIndex -1 (expected: no current tab) draws no underline beside the bar.
rdil_test!(ControlsPass5, tab_bar_no_current_no_stray_underline, {
    let mut s = screen();
    let bar = s.rect("#nbar");
    let it = s.find("#nbar").item();
    if let Some(u) = underline_of(s.cx(), it) {
        expect2!(u.x >= bar.x - 0.5 && u.x + u.w <= bar.x + bar.w + 0.5, format!("an underline, if any, is inside the bar {}, got {}", rs(bar), rs(u)));
    }
});

// SpinBox: Up and Down step it while its editor has the focus.
rdil_test!(ControlsPass5, spin_box_up_from_its_field, {
    let mut s = screen();
    // frames, not settle(): a focused editor's caret blinks for good.
    s.tap("#sp");
    s.frames(10);
    s.key(Key_Up, 0, "");
    s.frames(10);
    expect_compare!(s.sp_val(), 6);
});

// SpinBox bounds the value whichever way the range runs, and up goes toward `to`.
rdil_test!(ControlsPass5, spin_box_backwards_range, {
    let mut s = screen();
    expect_compare!(s.spr_val(), 5);
    call(&mut s, |k, cx, c, up| k.fn_spr_focus(cx, c, up));
    s.key(Key_Up, 0, "");
    settles(&mut s, "the key settles");
    expect_compare!(s.spr_val(), 4);
});

// the Tumbler keeps a currentIndex written before its model has rows.
rdil_test!(ControlsPass5, tumbler_index_survives_late_model, {
    let mut s = screen();
    call(&mut s, |k, cx, c, up| k.fn_tum_load(cx, c, up));
    settles(&mut s, "the model settles");
    expect_compare!(s.tum_idx(), 5);
});

// A press that said pressAndHold is not a click, and a checkable button is not toggled.
rdil_test!(ControlsPass5, round_button_hold_does_not_toggle, {
    let mut s = screen();
    s.long_press("#rb", 900);
    settles(&mut s, "the hold settles");
    expect_compare!(s.rb_holds(), 1);
    expect2!(!s.rb_on(), "the hold did not toggle it");
});

// the Menu.popup(x, y): a coordinate relative to its parent item.
rdil_test!(ControlsPass5, menu_popup_xy_is_parent_relative, {
    let mut s = screen();
    call(&mut s, |k, cx, c, up| k.fn_pop_at(cx, c, up));
    settles(&mut s, "the menu opens");
    let r = s.rect("#popItem");
    expect2!(r.w > 0.0, "the menu row was found");
    expect2!(r.x > 100.0 && r.y > 500.0, format!("the menu opened at its parent's (10, 10), near (110, 510); row at {}", rs(r)));
});

// A BusyIndicator whose parent is hidden draws nothing, so the screen goes idle.
rdil_test!(ControlsPass5, hidden_busy_indicator_lets_the_screen_idle, {
    let mut s = screen();
    call(&mut s, |k, cx, c, up| k.fn_busy_start(cx, c, up));
    expect2!(s.settle(300), "the screen still settles with the hidden spinner running");
});

// TextField is a TextInput: its validator refuses what cannot become acceptable.
rdil_test!(ControlsPass5, text_field_validator, {
    let mut s = screen();
    call(&mut s, |k, cx, c, up| k.fn_tfv_focus(cx, c, up));
    s.frames(5);
    s.type_text("1a23");
    s.frames(5);
    expect2!(s.tfv_text() == "12", format!("the validator kept '12' (got '{}')", s.tfv_text()));
    expect2!(s.tfv_ok(), "and it is acceptable");
});

// MenuItems in a ButtonGroup are radio choices.
rdil_test!(ControlsPass5, menu_items_in_a_group, {
    let mut s = screen();
    call(&mut s, |k, cx, c, up| k.fn_sort_open(cx, c, up));
    settles(&mut s, "the menu opens");
    s.tap("#sortDate");
    settles(&mut s, "the pick settles");
    expect2!(s.by_date() && !s.by_name(), "Date is the one checked");
    call(&mut s, |k, cx, c, up| k.fn_sort_open(cx, c, up));
    settles(&mut s, "the menu opens again");
    s.tap("#sortDate");
    settles(&mut s, "the pick settles");
    expect2!(s.by_date(), "picking the checked one leaves it checked");
});

rdil_test!(ControlsPass5, menu_and_drawer_about_to_show_hide, {
    let mut s = screen();
    call(&mut s, |k, cx, c, up| k.fn_shy_open(cx, c, up));
    settles(&mut s, "the menu opens");
    expect_compare!(s.menu_shows(), 1);
    s.tap("#shyItem");
    settles(&mut s, "the pick settles");
    expect_compare!(s.menu_hides(), 1);
    call(&mut s, |k, cx, c, up| k.fn_shy_open(cx, c, up));
    settles(&mut s, "the menu opens again");
    s.key(Key_Escape, 0, "");
    settles(&mut s, "Escape settles");
    expect_compare!(s.menu_shows(), 2);
    expect_compare!(s.menu_hides(), 2);
    call(&mut s, |k, cx, c, up| k.fn_drw_open(cx, c, up));
    settles(&mut s, "the drawer opens");
    expect_compare!(s.drawer_shows(), 1);
    call(&mut s, |k, cx, c, up| k.fn_drw_close(cx, c, up));
    settles(&mut s, "the drawer closes");
    expect_compare!(s.drawer_hides(), 1);
    expect_compare!(s.drawer_shows(), 1);
});

rdil_test!(ControlsPass5, stack_view_clear_pop_to_get_current, {
    let mut s = screen();
    expect_compare!(s.stk_depth(), 1);
    expect2!(s.stk_top_is0() && !s.stk_empty(), "page 0 is current");
    call(&mut s, |k, cx, c, up| k.fn_stk_push_two(cx, c, up));
    settles(&mut s, "the pushes settle");
    expect_compare!(s.stk_depth(), 3);
    expect2!(s.stk_top_is2(), "page 2 is current");
    expect2!(s.stk_get1(), "get(1) is page 1");
    call(&mut s, |k, cx, c, up| k.fn_stk_pop_to0(cx, c, up));
    settles(&mut s, "the pop settles");
    expect_compare!(s.stk_depth(), 1);
    expect2!(s.stk_top_is0(), "back on page 0");
    call(&mut s, |k, cx, c, up| k.fn_stk_clear(cx, c, up));
    settles(&mut s, "the clear settles");
    expect_compare!(s.stk_depth(), 0);
    expect2!(s.stk_empty() && !s.stk_top_is0(), "empty, nothing current");
});

rdil_test_main!();
