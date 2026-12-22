//! Background-input probe (2026-11-17): a control on a page that is not shown cannot have
//! its value changed by keys, the wheel, a held pointer, a Shortcut or Keys.forwardTo --
//! DIL's tests/regress/bg-input-1117/bg_input_1117_dtest.cpp against
//! screens/bg-input-probe.dil. Every check expects NO change.

use rdil_test::screen::{Screen, ScreenOptions};
use rdil_test::{expect2, rdil_test, rdil_test_main};
use rdil_test_controls::style::bg_input_probe::BgInputProbe;
use rdil_ui::generated::NoUp;
use rdil_ui::input::{InputKind, LEFT_BUTTON, PointerDevice};
use rdil_ui::keys::*;
use rdil_ui::{Ctx, Cx};

type P = BgInputProbe;
type S = Screen<P>;

fn screen() -> S {
    let mut s: S = Screen::with(ScreenOptions { width: 800.0, height: 600.0, scale: 1.0, dt: 1.0 / 60.0, ..Default::default() });
    expect2!(s.settle(2000), "settles");
    s
}

fn call(s: &mut S, f: fn(&mut P, &mut Cx, &Ctx, &mut NoUp)) {
    s.call_with(|k, cx, c| f(k, cx, c, &mut NoUp));
}

fn right(s: &mut S) {
    s.key(Key_Right, 0, "");
}

fn mouse(s: &mut S, kind: InputKind, x: f32, y: f32) {
    s.input(kind, 0, x, y, PointerDevice::Mouse, LEFT_BUTTON);
    s.frame();
}

// ---- A: StackLayout --------------------------------------------------------------
rdil_test!(BgInput, stacklayout_keys, {
    let mut s = screen();
    call(&mut s, |k, cx, c, up| k.fn_focus_sl_a(cx, c, up));
    right(&mut s);
    let before = s.sl_a_value();
    expect2!(before == 6.0, format!("control check: Right on the shown, focused slider steps it ({before})"));
    call(&mut s, |k, cx, c, up| k.fn_show_a1(cx, c, up));
    s.settle(2000);
    right(&mut s);
    right(&mut s);
    expect2!(s.sl_a_value() == before, format!("A keys: slider on hidden StackLayout page went {before} -> {}", s.sl_a_value()));
});

rdil_test!(BgInput, stacklayout_wheel, {
    let mut s = screen();
    let r = s.rect("#slA");
    call(&mut s, |k, cx, c, up| k.fn_show_a1(cx, c, up));
    s.settle(2000);
    s.wheel(r.x + r.w * 0.5, r.y + r.h * 0.5, 0.0, 1.0);
    s.wheel(r.x + r.w * 0.5, r.y + r.h * 0.5, 0.0, 1.0);
    expect2!(s.sl_a_value() == 5.0, format!("A wheel: hidden page's slider is {}", s.sl_a_value()));
});

rdil_test!(BgInput, stacklayout_held_pointer, {
    let mut s = screen();
    let r = s.rect("#slA");
    let (x, y) = (r.x + r.w * 0.5, r.y + r.h * 0.5);
    mouse(&mut s, InputKind::Press, x, y);
    let at_press = s.sl_a_value();
    call(&mut s, |k, cx, c, up| k.fn_show_a1(cx, c, up)); // the page goes while the button is held
    mouse(&mut s, InputKind::Move, x + 60.0, y);
    mouse(&mut s, InputKind::Move, x + 90.0, y);
    mouse(&mut s, InputKind::Release, x + 90.0, y);
    s.settle(2000);
    expect2!(s.sl_a_value() == at_press, format!("A grab: slider dragged after its page was hidden went {at_press} -> {}", s.sl_a_value()));
});

rdil_test!(BgInput, stacklayout_shortcut, {
    let mut s = screen();
    s.key('K' as i32, ControlModifier, "");
    expect2!(s.a_shortcut() == 1, format!("control check: Ctrl+K on the shown page fires ({})", s.a_shortcut()));
    call(&mut s, |k, cx, c, up| k.fn_show_a1(cx, c, up));
    s.settle(2000);
    s.key('K' as i32, ControlModifier, "");
    expect2!(s.a_shortcut() == 1, format!("A shortcut: a Shortcut on the hidden StackLayout page fired; count {}", s.a_shortcut()));
});

// ---- B: StackView ----------------------------------------------------------------
rdil_test!(BgInput, stackview_keys_and_wheel, {
    let mut s = screen();
    let r = s.rect("#slB");
    call(&mut s, |k, cx, c, up| k.fn_focus_sl_b(cx, c, up));
    call(&mut s, |k, cx, c, up| k.fn_push_bb(cx, c, up));
    s.settle(2000);
    right(&mut s);
    s.wheel(r.x + r.w * 0.5, r.y + r.h * 0.5, 0.0, 1.0);
    expect2!(s.sl_b_value() == 5.0, format!("B settled: slider under the top page is {}", s.sl_b_value()));
    // The wheel above landed on the top page's slider, which sits at the same spot.
    let start = s.sl_bb_value();
    call(&mut s, |k, cx, c, up| k.fn_focus_sl_bb(cx, c, up));
    right(&mut s);
    let after_key = s.sl_bb_value();
    s.wheel(r.x + r.w * 0.5, r.y + r.h * 0.5, 0.0, 1.0);
    expect2!(after_key == start + 1.0, format!("control check: the top page's slider takes a key: {start} -> {after_key}"));
    expect2!(s.sl_bb_value() > after_key, format!("control check: the top page's slider takes the wheel: {}", s.sl_bb_value()));
});

rdil_test!(BgInput, stackview_during_push, {
    let mut s = screen();
    let r = s.rect("#slB");
    call(&mut s, |k, cx, c, up| k.fn_focus_sl_b(cx, c, up));
    call(&mut s, |k, cx, c, up| k.fn_push_bb(cx, c, up)); // the 300 ms slide is still going
    s.wheel(r.x + 20.0, r.y + r.h * 0.5, 0.0, 1.0);
    let after_wheel = s.sl_b_value();
    right(&mut s);
    let after_key = s.sl_b_value();
    s.settle(2000);
    expect2!(after_wheel == 5.0, format!("B busy wheel: slider on the page being covered went 5 -> {after_wheel}"));
    expect2!(after_key == after_wheel, format!("B busy key: slider on the page being covered went {after_wheel} -> {after_key}"));
});

// ---- C: SwipeView ----------------------------------------------------------------
rdil_test!(BgInput, swipeview_keys_after_page_change, {
    let mut s = screen();
    call(&mut s, |k, cx, c, up| k.fn_focus_sl_c(cx, c, up));
    call(&mut s, |k, cx, c, up| k.fn_swipe_c1(cx, c, up));
    s.settle(2000);
    expect2!(s.c_index() == 1, "on page 2");
    right(&mut s);
    right(&mut s);
    expect2!(s.sl_c_value() == 5.0, format!("C keys: slider on the SwipeView page scrolled away went 5 -> {}", s.sl_c_value()));
});

rdil_test!(BgInput, swipeview_tab_reaches_offscreen_page, {
    let mut s = screen();
    call(&mut s, |k, cx, c, up| k.fn_swipe_c1(cx, c, up));
    s.settle(2000);
    call(&mut s, |k, cx, c, up| k.fn_park(cx, c, up));
    let (mut reached, mut reached_current) = (false, false);
    for _ in 0..16 {
        s.key(Key_Tab, 0, "");
        reached |= s.sl_c_focus();
        if s.sl_c1_focus() && !reached_current {
            reached_current = true;
            right(&mut s);
            expect2!(s.sl_c1_value() == 6.0, format!("control check: Right on the shown page's slider stepped it to {}", s.sl_c1_value()));
        }
    }
    expect2!(reached_current, "control check: Tab reaches the slider on the SwipeView page shown");
    expect2!(!reached, "C tab: Tab moved focus onto a slider on a SwipeView page that is not shown");
});

rdil_test!(BgInput, swipeview_wheel_offscreen, {
    let mut s = screen();
    // Page 2's slider lies logically at x 310..510, outside the clipped view.
    s.wheel(400.0, 260.0, 0.0, 1.0);
    expect2!(s.sl_c1_value() == 5.0, format!("C wheel: offscreen page's slider is {}", s.sl_c1_value()));
});

// ---- D: visible: false -----------------------------------------------------------
rdil_test!(BgInput, hidden_parent_keys_and_wheel, {
    let mut s = screen();
    let r = s.rect("#slD");
    call(&mut s, |k, cx, c, up| k.fn_focus_sl_d(cx, c, up));
    call(&mut s, |k, cx, c, up| k.fn_hide_d(cx, c, up));
    s.settle(2000);
    right(&mut s);
    s.wheel(r.x + r.w * 0.5, r.y + r.h * 0.5, 0.0, 1.0);
    expect2!(s.sl_d_value() == 5.0, format!("D: slider whose parent is hidden is {}", s.sl_d_value()));
});

// ---- F: open ComboBox list -------------------------------------------------------
rdil_test!(BgInput, combo_list_open_when_page_goes, {
    let mut s = screen();
    s.tap("#cbF");
    s.settle(2000);
    expect2!(s.cb_f_open(), "control check: the list opened");
    call(&mut s, |k, cx, c, up| k.fn_show_f1(cx, c, up));
    s.settle(2000);
    s.key(Key_Down, 0, "");
    s.key(Key_Return, 0, "");
    s.settle(2000);
    expect2!(s.cb_f_index() == 0, format!("F keys: ComboBox on the hidden page picked index {}", s.cb_f_index()));
});

rdil_test!(BgInput, combo_list_open_when_page_goes_click, {
    let mut s = screen();
    let r = s.rect("#cbF");
    s.tap("#cbF");
    s.settle(2000);
    expect2!(s.cb_f_open(), "control check: the list opened");
    call(&mut s, |k, cx, c, up| k.fn_show_f1(cx, c, up));
    s.settle(2000);
    // Rows run down from the box (or over it); try a few points under it.
    let mut dy = 20.0;
    while dy <= 160.0 && s.cb_f_index() == 0 && s.cb_f_open() {
        s.tap_at(r.x + r.w * 0.5, r.y + r.h + dy);
        s.settle(2000);
        dy += 20.0;
    }
    expect2!(s.cb_f_index() == 0, format!("F click: ComboBox on the hidden page picked index {}", s.cb_f_index()));
});

// ---- E: Keys.forwardTo -----------------------------------------------------------
rdil_test!(BgInput, forward_to_hidden_page, {
    let mut s = screen();
    call(&mut s, |k, cx, c, up| k.fn_focus_fwd_e(cx, c, up));
    right(&mut s);
    right(&mut s);
    expect2!(s.sl_e_value() == 5.0, format!("E forwardTo: slider on a hidden StackLayout page went 5 -> {}", s.sl_e_value()));
});

rdil_test_main!();
