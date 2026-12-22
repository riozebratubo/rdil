//! Controls review 2026-11-23e (DIL's tests/controls-core/review_1123e_probe_dtest.cpp),
//! against screens/review-1123e-probe.dil: handlers that fight the control -- a screen's
//! own handler writes back into the control that called it (veto, clamp, reformat,
//! re-open), or takes the control away from inside its own signal.

use rdil_test::screen::{Screen, ScreenOptions};
use rdil_test::{compare, rdil_test, rdil_test_main, verify};
use rdil_test_controls::style::review_1123e_probe::*;
use rdil_ui::generated::NoUp;
use rdil_ui::input::{InputKind, LEFT_BUTTON, PointerDevice};
use rdil_ui::keys::*;
use rdil_ui::popup::{any_open, top_frame};
use rdil_ui::{Component, Ctx, Cx};

fn opts() -> ScreenOptions {
    ScreenOptions { width: 1000.0, height: 760.0, scale: 1.0, ..Default::default() }
}

fn screen<T: Component>() -> Screen<T> {
    let mut s: Screen<T> = Screen::with(opts());
    s.frames(2);
    s
}

/// DIL's `s.call(&P::fn_x)`.
fn call<T: Component>(s: &mut Screen<T>, f: fn(&mut T, &mut Cx, &Ctx, &mut NoUp)) {
    s.call_with(|k, cx, c| f(k, cx, c, &mut NoUp));
}

/// DIL's press / move / release with the mouse (pointer 1): the event and its frame.
fn mouse<T: Component>(s: &mut Screen<T>, kind: InputKind, x: f32, y: f32) {
    s.input(kind, 1, x, y, PointerDevice::Mouse, LEFT_BUTTON);
    s.frame();
}

fn key<T: Component>(s: &mut Screen<T>, code: i32) {
    s.key(code, 0, "");
}

fn up_now<T: Component>(s: &mut Screen<T>) -> bool {
    any_open(s.cx())
}

/// Tap row i of n of the open popup (rows of equal height, from its top).
fn tap_popup_row<T: Component>(s: &mut Screen<T>, i: i32, n: i32) {
    let tf = top_frame(s.cx());
    println!("popup frame {:.0},{:.0} {:.0}x{:.0}", tf.x, tf.y, tf.w, tf.h);
    let rh = tf.h / n as f32;
    s.tap_at(tf.x + tf.w / 2.0, tf.y + rh * (i as f32 + 0.5));
}

/// The After button still answers a tap.
fn tap_after<T: Component>(s: &mut Screen<T>, taps: fn(&Screen<T>) -> i32) {
    let before = taps(s);
    s.tap("#after");
    s.frames(2);
    compare!(taps(s), before + 1);
}

// ---- Review1123eFight ----

type F = Review1123eFight;

rdil_test!(Ctl1123e, slider_clamped_in_handler, {
    let mut s = screen::<F>();
    let r = s.rect("#sl");
    // Drag the handle from the left to 90%.
    mouse(&mut s, InputKind::Press, r.x + 2.0, r.y + r.h / 2.0);
    for i in 1..=10 {
        mouse(&mut s, InputKind::Move, r.x + 2.0 + (r.w * 0.9 - 2.0) * i as f32 / 10.0, r.y + r.h / 2.0);
    }
    println!("mid-drag: value {:.2} position {:.3} visual {:.3}", s.sl_value(), s.sl_pos(), s.sl_vis());
    mouse(&mut s, InputKind::Release, r.x + r.w * 0.9, r.y + r.h / 2.0);
    s.frames(3);
    println!("released: value {:.2} position {:.3} visual {:.3}", s.sl_value(), s.sl_pos(), s.sl_vis());
    compare!(s.sl_value(), 50.0);
    verify!(s.sl_pos() > 0.49 && s.sl_pos() < 0.51);
    // Keys from 50 go nowhere.
    key(&mut s, Key_Right);
    s.frames(2);
    compare!(s.sl_value(), 50.0);
    verify!(s.sl_pos() > 0.49 && s.sl_pos() < 0.51);
});

rdil_test!(Ctl1123e, checkbox_vetoed, {
    let mut s = screen::<F>();
    s.tap("#cb");
    s.frames(3);
    verify!(!s.cb_checked());
    compare!(s.cb_state(), 0);
    key(&mut s, Key_Space);
    s.frames(3);
    verify!(!s.cb_checked());
    compare!(s.cb_state(), 0);
});

rdil_test!(Ctl1123e, switch_reverted, {
    let mut s = screen::<F>();
    s.tap("#sw");
    s.frames(3);
    s.advance(400);
    println!("switch: checked {} position {:.3}", s.sw_checked(), s.sw_pos());
    verify!(!s.sw_checked());
    verify!(s.sw_pos() < 0.01);
});

rdil_test!(Ctl1123e, spinbox_clamped, {
    let mut s = screen::<F>();
    s.tap("#sp");
    s.frames(2);
    for _ in 0..3 {
        key(&mut s, Key_Up);
    }
    s.frames(2);
    compare!(s.sp_value(), 50);
    compare!(s.sp_text(), "50");
    s.key(Key_A, ControlModifier, "");
    s.type_text("77");
    key(&mut s, Key_Return);
    s.frames(3);
    println!("spin after typing 77: value {} text '{}'", s.sp_value(), s.sp_text());
    compare!(s.sp_value(), 50);
    compare!(s.sp_text(), "50");
});

rdil_test!(Ctl1123e, combo_reset_on_activated, {
    let mut s = screen::<F>();
    s.tap("#co");
    s.frames(5);
    s.advance(300);
    tap_popup_row(&mut s, 2, 4);
    s.frames(5);
    s.advance(300);
    let up = up_now(&mut s);
    println!("combo: index {} text '{}' popup {up}", s.co_index(), s.co_text());
    compare!(s.co_index(), 0);
    compare!(s.co_text(), "A");
    verify!(!up_now(&mut s));
});

rdil_test!(Ctl1123e, combo_refuses_row, {
    let mut s = screen::<F>();
    s.tap("#co2");
    s.frames(3);
    s.advance(300);
    key(&mut s, Key_Escape);
    s.frames(3);
    s.advance(300);
    key(&mut s, Key_Down);
    key(&mut s, Key_Down);
    s.frames(3);
    println!("combo2 after Down Down: index {} text '{}'", s.co2_index(), s.co2_text());
    compare!(s.co2_index(), 1);
    compare!(s.co2_text(), "B");
});

rdil_test!(Ctl1123e, tabbar_refuses_tab, {
    let mut s = screen::<F>();
    s.tap("#t2");
    s.frames(3);
    s.advance(400);
    compare!(s.tb_index(), 0);
    verify!(s.t0_checked());
    verify!(!s.t2_checked());
});

rdil_test!(Ctl1123e, textfield_upper, {
    let mut s = screen::<F>();
    s.tap("#tf");
    s.frames(2);
    s.type_text("abc");
    s.frames(2);
    compare!(s.tf_text(), "ABC");
    compare!(s.tf_cursor(), 3);
    key(&mut s, Key_Left);
    s.type_text("x");
    s.frames(2);
    println!("tf after Left x: '{}' cursor {}", s.tf_text(), s.tf_cursor());
    compare!(s.tf_text(), "ABXC");
});

rdil_test!(Ctl1123e, textfield_cut, {
    let mut s = screen::<F>();
    s.tap("#tf2");
    s.frames(2);
    s.type_text("abcdef");
    s.frames(2);
    compare!(s.tf2_text(), "abcd");
    compare!(s.tf2_cursor(), 4);
});

rdil_test!(Ctl1123e, dial_snapped_back, {
    let mut s = screen::<F>();
    let r = s.rect("#dl");
    let (cx, cy) = (r.x + r.w / 2.0, r.y + r.h / 2.0);
    mouse(&mut s, InputKind::Press, cx + 1.0, cy - r.h * 0.4);
    for i in 1..=8 {
        mouse(&mut s, InputKind::Move, cx + r.w * 0.05 * i as f32, cy - r.h * 0.4 + r.h * 0.05 * i as f32);
    }
    println!("dial mid-drag: value {:.2} position {:.3}", s.dl_value(), s.dl_pos());
    mouse(&mut s, InputKind::Release, cx + r.w * 0.4, cy);
    s.frames(3);
    compare!(s.dl_value(), 0.0);
    verify!(s.dl_pos() < 0.01);
});

rdil_test!(Ctl1123e, tumbler_capped, {
    let mut s = screen::<F>();
    let r = s.rect("#tu");
    s.swipe_at(r.x + r.w / 2.0, r.y + r.h * 0.8, 0.0, -r.h * 0.7, 300);
    s.frames(10);
    s.advance(1500);
    s.settle(2000);
    println!("tumbler: index {}", s.tu_index());
    compare!(s.tu_index(), 3);
});

rdil_test!(Ctl1123e, button_disabled_on_press, {
    let mut s = screen::<F>();
    let r = s.rect("#bd");
    mouse(&mut s, InputKind::Press, r.x + r.w / 2.0, r.y + r.h / 2.0);
    s.frames(2);
    mouse(&mut s, InputKind::Release, r.x + r.w / 2.0, r.y + r.h / 2.0);
    s.frames(2);
    println!("bd after release: pressed {} down {} clicks {}", s.bd_pressed(), s.bd_down(), s.bd_clicks());
    verify!(!s.bd_pressed());
    verify!(!s.bd_down());
    compare!(s.bd_clicks(), 0);
    call(&mut s, |k, cx, c, up| k.fn_enable_bd(cx, c, up));
    s.frames(2);
    verify!(!s.bd_pressed());
    verify!(!s.bd_down());
    tap_after(&mut s, |s| s.taps());
});

rdil_test!(Ctl1123e, button_pressed_signal, {
    let mut s = screen::<F>();
    let r = s.rect("#bp");
    mouse(&mut s, InputKind::Press, r.x + r.w / 2.0, r.y + r.h / 2.0);
    compare!(s.bp_count(), 1);
    compare!(s.bp_clicks(), 0);
    mouse(&mut s, InputKind::Release, r.x + r.w / 2.0, r.y + r.h / 2.0);
    s.frames(2);
    compare!(s.bp_count(), 1);
    compare!(s.bp_clicks(), 1);
    // Tab to it and press Space.
    for _ in 0..30 {
        if s.bp_count() >= 2 {
            break;
        }
        key(&mut s, Key_Tab);
        s.key_down(Key_Space, 0, " ");
        s.frames(1);
        if s.bp_count() < 2 {
            s.key_up(Key_Space, 0, " ");
        }
    }
    s.key_up(Key_Space, 0, " ");
    s.frames(2);
    println!("bp after Space: pressed signals {} clicks {}", s.bp_count(), s.bp_clicks());
    compare!(s.bp_count(), 2);
    compare!(s.bp_clicks(), 2);
    // autoRepeat: one at the press and one after each repeat.
    let q = s.rect("#br");
    mouse(&mut s, InputKind::Press, q.x + q.w / 2.0, q.y + q.h / 2.0);
    for _ in 0..20 {
        s.advance(50); // 1 s: delay 300 + repeats every 100
    }
    mouse(&mut s, InputKind::Release, q.x + q.w / 2.0, q.y + q.h / 2.0);
    s.frames(2);
    println!("br pressed signals over 1 s: {}", s.br_count());
    verify!(s.br_count() >= 5);
});

rdil_test!(Ctl1123e, rangeslider_first_kept_below, {
    let mut s = screen::<F>();
    let r = s.rect("#rs");
    // first handle at 10%; drag it to 90%.
    let (y, x0) = (r.y + r.h / 2.0, r.x + r.w * 0.10);
    mouse(&mut s, InputKind::Press, x0, y);
    for i in 1..=10 {
        mouse(&mut s, InputKind::Move, x0 + r.w * 0.08 * i as f32, y);
    }
    println!("rs mid-drag: first {:.2} pos {:.3}", s.rs_first(), s.rs_first_pos());
    mouse(&mut s, InputKind::Release, x0 + r.w * 0.8, y);
    s.frames(3);
    println!("rs released: first {:.2} pos {:.3}", s.rs_first(), s.rs_first_pos());
    verify!(s.rs_first() <= 50.01);
});

// ---- Review1123eFightPop ----

type FP = Review1123eFightPop;

rdil_test!(Ctl1123e, dialog_reopened_from_accepted, {
    let mut s = screen::<FP>();
    call(&mut s, |k, cx, c, up| k.fn_open_dlg(cx, c, up));
    s.frames(5);
    s.advance(400);
    key(&mut s, Key_Return);
    s.frames(5);
    s.advance(600);
    s.frames(3);
    println!("dlg after first Ok: acc {} opened {} visible {}", s.acc(), s.dlg_open(), s.dlg_visible());
    compare!(s.acc(), 1);
    verify!(s.dlg_open());
    verify!(s.dlg_visible());
    key(&mut s, Key_Return);
    s.frames(5);
    s.advance(600);
    s.frames(3);
    compare!(s.acc(), 2);
    verify!(!s.dlg_visible());
    verify!(!up_now(&mut s));
});

rdil_test!(Ctl1123e, popup_reopened_from_closed, {
    let mut s = screen::<FP>();
    call(&mut s, |k, cx, c, up| k.fn_open_pop(cx, c, up));
    s.frames(5);
    s.advance(400);
    key(&mut s, Key_Escape);
    s.frames(5);
    s.advance(600);
    s.frames(3);
    println!("pop after Esc: pc {} opened {} visible {}", s.pc(), s.pop_open(), s.pop_visible());
    compare!(s.pc(), 1);
    verify!(s.pop_open());
    verify!(s.pop_visible());
    key(&mut s, Key_Escape);
    s.frames(5);
    s.advance(600);
    s.frames(3);
    compare!(s.pc(), 2);
    verify!(!s.pop_visible());
});

rdil_test!(Ctl1123e, popup_closed_from_opened, {
    let mut s = screen::<FP>();
    call(&mut s, |k, cx, c, up| k.fn_open_pop2(cx, c, up));
    s.frames(5);
    s.advance(600);
    s.frames(3);
    println!("pop2: po2 {} opened {} visible {}", s.po2(), s.pop2_open(), s.pop2_visible());
    verify!(!s.pop2_visible());
    verify!(!up_now(&mut s));
    tap_after(&mut s, |s| s.taps());
});

rdil_test!(Ctl1123e, dialog_rejected_from_opened, {
    let mut s = screen::<FP>();
    call(&mut s, |k, cx, c, up| k.fn_open_dlg2(cx, c, up));
    s.frames(5);
    s.advance(600);
    s.frames(3);
    verify!(!s.dlg2_visible());
    verify!(!up_now(&mut s));
    tap_after(&mut s, |s| s.taps());
});

rdil_test!(Ctl1123e, combo_model_swapped_on_activated, {
    let mut s = screen::<FP>();
    s.tap("#co");
    s.frames(5);
    s.advance(300);
    tap_popup_row(&mut s, 2, 4);
    s.frames(5);
    s.advance(300);
    println!("combo swap: index {} text '{}' count {}", s.co_index(), s.co_text(), s.co_count());
    compare!(s.co_count(), 2);
    verify!(s.co_index() < 2);
    verify!(!up_now(&mut s));
});

// ---- Review1123eFightGone ----

type FG = Review1123eFightGone;

fn after_gone(s: &mut Screen<FG>, what: &str) {
    s.frames(5);
    s.advance(500);
    let up = up_now(s);
    println!("{what}: any popup {up}");
    verify!(!up);
    for k in [Key_Tab, Key_Escape, Key_Return] {
        key(s, k);
    }
    s.frames(3);
    let before = s.taps();
    s.tap("#after");
    s.frames(3);
    compare!(s.taps(), before + 1);
}

rdil_test!(Ctl1123e, gone_on_own_click, {
    let mut s = screen::<FG>();
    s.tap("Button{text='Gone on click'}");
    s.frames(2);
    compare!(s.show_b(), false);
    after_gone(&mut s, "selfClick");
});

rdil_test!(Ctl1123e, gone_on_own_press, {
    let mut s = screen::<FG>();
    s.tap("Button{text='Gone on press'}");
    s.frames(2);
    compare!(s.show_p(), false);
    after_gone(&mut s, "selfPress");
});

rdil_test!(Ctl1123e, combo_gone_on_activated, {
    let mut s = screen::<FG>();
    s.tap("ComboBox");
    s.frames(5);
    s.advance(300);
    tap_popup_row(&mut s, 1, 3);
    s.frames(3);
    compare!(s.show_co(), false);
    after_gone(&mut s, "combo");
});

rdil_test!(Ctl1123e, dialog_gone_on_accepted, {
    let mut s = screen::<FG>();
    call(&mut s, |k, cx, c, up| k.fn_open_dlg(cx, c, up));
    s.frames(5);
    s.advance(400);
    key(&mut s, Key_Return);
    s.frames(3);
    compare!(s.show_dlg(), false);
    after_gone(&mut s, "dialog");
});

rdil_test!(Ctl1123e, menu_gone_on_triggered, {
    let mut s = screen::<FG>();
    call(&mut s, |k, cx, c, up| k.fn_open_menu(cx, c, up));
    s.frames(5);
    s.advance(300);
    tap_popup_row(&mut s, 0, 2);
    s.frames(3);
    compare!(s.show_menu(), false);
    after_gone(&mut s, "menu");
});

rdil_test!(Ctl1123e, swipe_to_delete, {
    let mut s = screen::<FG>();
    // Swipe row 1 left to show Delete, tap it.
    let r = s.rect("SwipeDelegate:nth(1)");
    s.swipe_at(r.x + r.w * 0.8, r.y + r.h / 2.0, -r.w * 0.7, 0.0, 300);
    s.frames(5);
    s.advance(500);
    s.tap("Button{text='Delete'}");
    s.frames(5);
    s.advance(500);
    println!("swipe delete: removed {} n {}", s.removed(), s.n());
    compare!(s.removed(), 1);
    compare!(s.n(), 4);
    for i in 0..4 {
        let ri = s.rect(&format!("SwipeDelegate:nth({i})"));
        println!("row{i} at {:.0},{:.0} {:.0}x{:.0}", ri.x, ri.y, ri.w, ri.h);
    }
    after_gone(&mut s, "swipe");
});

// ---- Review1123eFight2 ----

type F2 = Review1123eFight2;

rdil_test!(Ctl1123e, sliders_kept_together, {
    let mut s = screen::<F2>();
    let r = s.rect("#a");
    mouse(&mut s, InputKind::Press, r.x + 2.0, r.y + r.h / 2.0);
    for i in 1..=10 {
        mouse(&mut s, InputKind::Move, r.x + 2.0 + r.w * 0.037 * i as f32, r.y + r.h / 2.0);
    }
    mouse(&mut s, InputKind::Release, r.x + 2.0 + r.w * 0.37, r.y + r.h / 2.0);
    s.frames(3);
    println!("pair released: a {:.2}/{:.3} b {:.2}/{:.3}", s.a_value(), s.a_pos(), s.b_value(), s.b_pos());
    compare!(s.a_value(), s.b_value());
    verify!((s.a_pos() - s.a_value() / 100.0).abs() < 0.01);
    verify!((s.b_pos() - s.b_value() / 100.0).abs() < 0.01);
});

rdil_test!(Ctl1123e, editable_combo_adds_typed, {
    let mut s = screen::<F2>();
    s.tap("#ec");
    s.frames(2);
    if up_now(&mut s) {
        key(&mut s, Key_Escape);
        s.frames(3);
    }
    s.key(Key_A, ControlModifier, "");
    s.type_text("Plum");
    key(&mut s, Key_Return);
    s.frames(5);
    s.advance(100);
    s.frames(3);
    println!("editable: index {} count {} edit '{}' current '{}'", s.ec_index(), s.ec_count(), s.ec_edit(), s.ec_text());
    compare!(s.ec_count(), 3);
    compare!(s.ec_index(), 2); // the row just added is made current
    compare!(s.ec_edit(), "Plum");
    compare!(s.ec_text(), "Plum");
});

rdil_test!(Ctl1123e, chat_send_clears, {
    let mut s = screen::<F2>();
    s.tap("#chat");
    s.frames(2);
    s.type_text("hello");
    key(&mut s, Key_Return);
    s.frames(3);
    compare!(s.chat_text(), "");
    compare!(s.chat_cursor(), 0);
    compare!(s.sent_count(), 1);
    verify!(s.chat_focus());
    s.type_text("again");
    key(&mut s, Key_Return);
    s.frames(3);
    compare!(s.chat_text(), "");
    compare!(s.sent_count(), 2);
    // Ctrl+Z after a send: what does it bring back? (expected: setText clears the undo stack.)
    s.key(Key_Z, ControlModifier, "");
    s.frames(2);
    println!("chat after undo: '{}'", s.chat_text());
});

rdil_test!(Ctl1123e, phone_format, {
    let mut s = screen::<F2>();
    s.tap("#ph");
    s.frames(2);
    s.type_text("1234567");
    s.frames(2);
    compare!(s.ph_text(), "123-4567");
    compare!(s.ph_cursor(), 8);
    for _ in 0..4 {
        key(&mut s, Key_Backspace);
    }
    s.frames(2);
    println!("phone after 4 BS: '{}' cursor {}", s.ph_text(), s.ph_cursor());
    key(&mut s, Key_Backspace);
    s.frames(2);
    println!("phone after 5 BS: '{}' cursor {}", s.ph_text(), s.ph_cursor());
});

rdil_test!(Ctl1123e, swipeview_refuses_page, {
    let mut s = screen::<F2>();
    s.call_with(|k, cx, c| k.fn_sv_to(cx, c, &mut NoUp, 1));
    s.advance(600);
    s.settle(2000);
    let r = s.rect("#sv");
    s.swipe_at(r.x + r.w * 0.8, r.y + r.h / 2.0, -r.w * 0.6, 0.0, 250);
    s.frames(3);
    s.advance(800);
    s.settle(2000);
    println!("sv after swipe: index {} pos {:.3}", s.sv_index(), s.sv_pos());
    compare!(s.sv_index(), 1);
    verify!((s.sv_pos() - 1.0).abs() < 0.01);
    s.call_with(|k, cx, c| k.fn_sv_to(cx, c, &mut NoUp, 2));
    s.advance(800);
    s.settle(2000);
    compare!(s.sv_index(), 1);
    verify!((s.sv_pos() - 1.0).abs() < 0.01);
});

rdil_test!(Ctl1123e, spin_grows_range, {
    let mut s = screen::<F2>();
    s.tap("#grow");
    s.frames(2);
    for _ in 0..6 {
        key(&mut s, Key_Up);
        s.frames(1);
    }
    s.frames(2);
    println!("grow: value {} to {}", s.grow_value(), s.grow_to());
    compare!(s.grow_value(), 6);
    compare!(s.grow_to(), 9);
});

rdil_test!(Ctl1123e, spin_fought_while_held, {
    let mut s = screen::<F2>();
    let r = s.rect("#hold");
    // Up is at the right end in most styles.
    let (ux, uy) = (r.x + r.w - 10.0, r.y + r.h / 2.0);
    mouse(&mut s, InputKind::Press, ux, uy);
    for _ in 0..30 {
        s.advance(50);
    }
    mouse(&mut s, InputKind::Release, ux, uy);
    s.frames(3);
    println!("hold: value {} text '{}'", s.hold_value(), s.hold_text());
    compare!(s.hold_value(), 10);
    compare!(s.hold_text(), "10");
});

rdil_test!(Ctl1123e, combo_model_swapped_on_index, {
    let mut s = screen::<F2>();
    s.tap("#cm");
    s.frames(3);
    s.advance(300);
    key(&mut s, Key_Down);
    key(&mut s, Key_Down);
    key(&mut s, Key_Return);
    s.frames(5);
    s.advance(300);
    println!("cm: index {} text '{}' open {}", s.cm_index(), s.cm_text(), s.cm_open());
    verify!(s.cm_index() >= 0 && s.cm_index() < 2);
    verify!(!s.cm_open());
});

rdil_test!(Ctl1123e, menu_item_unchecks_itself, {
    let mut s = screen::<F2>();
    call(&mut s, |k, cx, c, up| k.fn_open_menu(cx, c, up));
    s.frames(5);
    s.advance(300);
    key(&mut s, Key_Down);
    key(&mut s, Key_Return);
    s.frames(5);
    verify!(!s.mi_checked());
});

rdil_test!(Ctl1123e, drawer_reopens_once, {
    let mut s = screen::<F2>();
    call(&mut s, |k, cx, c, up| k.fn_open_drawer(cx, c, up));
    s.advance(600);
    s.settle(2000);
    key(&mut s, Key_Escape);
    s.frames(3);
    s.advance(800);
    s.settle(2000);
    println!("drawer after Esc: dc {} open {} pos {:.3}", s.dc(), s.dr_open(), s.dr_pos());
    compare!(s.dc(), 1);
    verify!(s.dr_open());
    verify!(s.dr_pos() > 0.99);
    key(&mut s, Key_Escape);
    s.frames(3);
    s.advance(800);
    s.settle(2000);
    compare!(s.dc(), 2);
    verify!(!s.dr_open());
});

rdil_test!(Ctl1123e, list_rows_remove_themselves, {
    let mut s = screen::<F2>();
    let r = s.rect("#lv");
    for _ in 0..3 {
        s.tap_at(r.x + r.w / 2.0, r.y + 48.0 * 1.5);
        s.frames(3);
        println!("lv: count {} current {}", s.lv_count(), s.lv_index());
    }
    compare!(s.lv_count(), 2);
    verify!(s.lv_index() < s.lv_count());
});

// ---- Review1123eFight3 ----

type F3 = Review1123eFight3;

rdil_test!(Ctl1123e, inline_rename_return, {
    let mut s = screen::<F3>();
    s.tap("#startEdit");
    s.frames(3);
    s.type_text("New");
    key(&mut s, Key_Return);
    s.frames(5);
    println!("rename Return: editing {} name '{}' commits {}", s.editing(), s.name(), s.commits());
    verify!(!s.editing());
    compare!(s.name(), "OldNew");
    compare!(s.commits(), 1);
    // Keys go on working.
    key(&mut s, Key_Tab);
    s.frames(2);
    tap_after(&mut s, |s| s.taps());
});

rdil_test!(Ctl1123e, inline_rename_tab_away, {
    let mut s = screen::<F3>();
    s.tap("#startEdit");
    s.frames(3);
    s.type_text("Other");
    key(&mut s, Key_Tab);
    s.frames(5);
    s.tap("#after");
    s.frames(3);
    println!("rename click-away: editing {} name '{}' commits {} taps {}", s.editing(), s.name(), s.commits(), s.taps());
    verify!(!s.editing());
    compare!(s.name(), "OldOther");
    compare!(s.commits(), 1);
    compare!(s.taps(), 1);
});

rdil_test!(Ctl1123e, menu_opens_dialog, {
    let mut s = screen::<F3>();
    call(&mut s, |k, cx, c, up| k.fn_open_menu(cx, c, up));
    s.frames(5);
    s.advance(300);
    key(&mut s, Key_Down);
    key(&mut s, Key_Return);
    s.frames(5);
    s.advance(400);
    println!("menu->dialog: menu {} ask {}", s.menu_visible(), s.ask_open());
    verify!(!s.menu_visible());
    verify!(s.ask_open());
    key(&mut s, Key_Return);
    s.frames(5);
    s.advance(400);
    compare!(s.asked(), 1);
    verify!(!s.ask_open());
    verify!(!up_now(&mut s));
});

rdil_test!(Ctl1123e, menuitem_and_swipedelegate_pressed, {
    let mut s = screen::<F3>();
    s.tap("#sd");
    s.frames(2);
    compare!(s.sdp(), 1);
    call(&mut s, |k, cx, c, up| k.fn_open_menu(cx, c, up));
    s.frames(5);
    s.advance(300);
    tap_popup_row(&mut s, 1, 2);
    s.frames(3);
    compare!(s.mip(), 1);
});

rdil_test!(Ctl1123e, chained_dialogs, {
    let mut s = screen::<F3>();
    call(&mut s, |k, cx, c, up| k.fn_open_d1(cx, c, up));
    s.frames(5);
    s.advance(400);
    key(&mut s, Key_Return);
    s.frames(5);
    s.advance(400);
    println!("chain: d1 {} d2 {}", s.d1_open(), s.d2_open());
    verify!(!s.d1_open());
    verify!(s.d2_open());
    key(&mut s, Key_Escape);
    s.frames(5);
    s.advance(400);
    verify!(!s.d2_open());
    compare!(s.second(), -1);
    verify!(!up_now(&mut s));
    tap_after(&mut s, |s| s.taps());
});

rdil_test!(Ctl1123e, tab_removes_itself, {
    let mut s = screen::<F3>();
    s.tap("text:'Gone'");
    s.frames(5);
    s.advance(400);
    println!("tab gone: index {} count {}", s.tb_index(), s.tb_count());
    compare!(s.tb_count(), 2);
    verify!(s.tb_index() >= 0 && s.tb_index() < 2);
    s.tap("text:'One'");
    s.frames(3);
    compare!(s.tb_index(), 1);
});

rdil_test!(Ctl1123e, combo_model_emptied_on_activated, {
    let mut s = screen::<F3>();
    s.tap("#co");
    s.frames(3);
    s.advance(300);
    key(&mut s, Key_Down);
    key(&mut s, Key_Return);
    s.frames(5);
    s.advance(300);
    println!("emptied: index {} text '{}' open {}", s.co_index(), s.co_text(), s.co_open());
    compare!(s.co_index(), -1);
    compare!(s.co_text(), "");
    verify!(!s.co_open());
    s.tap("#co");
    s.frames(3);
    s.advance(300);
    key(&mut s, Key_Down);
    key(&mut s, Key_Return);
    key(&mut s, Key_Escape);
    s.frames(3);
    compare!(s.co_index(), -1);
});

rdil_test!(Ctl1123e, list_model_replaced_in_click, {
    let mut s = screen::<F3>();
    let r = s.rect("#lv");
    s.tap_at(r.x + r.w / 2.0, r.y + 48.0 * 2.5);
    s.frames(5);
    println!("lv replaced: count {} current {}", s.lv_count(), s.lv_index());
    compare!(s.lv_count(), 2);
    verify!(s.lv_index() < 2);
    s.tap_at(r.x + r.w / 2.0, r.y + 48.0 * 0.5);
    s.frames(5);
    compare!(s.lv_index(), 0);
});

// ---- Review1123eHolder ----

rdil_test!(Ctl1123e, holder_writes_given_instance_property, {
    let mut s = screen::<Review1123eHolder>();
    compare!(s.seen_lim_(), 3);
    compare!(s.seen_count_(), 1);
    call(&mut s, |k, cx, c, up| k.fn_grow(cx, c, up));
    s.frames(2);
    call(&mut s, |k, cx, c, up| k.fn_add(cx, c, up));
    s.frames(2);
    println!("held: lim {} count {}", s.seen_lim_(), s.seen_count_());
    compare!(s.seen_lim_(), 9);
    compare!(s.seen_count_(), 2);
});

rdil_test_main!();
