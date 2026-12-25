//! Buttons, SpinBox, Drawer, Tumbler, Popup padding, the keyboard in dialogs and drawers,
//! focus held by a holder, a TabBar's focus, a ComboBox's rows, controls in a scaled holder
//! and a DropArea where it shows (DIL's tests/controls-core/ctl_1112_probe_dtest.cpp:
//! reviews 2026-11-12b to 11-24), against screens/ctl-1112-probe.dil. Each expectation is
//! what is expected, but where the comment says the answer is DIL's own.
//!
//! Left out: Ctl1113::a_popup_window_leaves_room_for_the_shadow_it_throws -- popups in
//! windows of their own (DIL's PopupHost): the hosts have them (R10-R13), but rdil_test's
//! Screen has no PopupHost stand-in yet (TEST_PARITY.md, owed). The Tumbler's
//! picture case needs `--features grab`.

use rdil_test::screen::{Screen, ScreenOptions};
use rdil_test::{compare, expect, expect_compare, rdil_test, rdil_test_main, verify, verify2};
use rdil_test_controls::style::ctl_1112_probe::*;
use rdil_ui::generated::NoUp;
use rdil_ui::input::{InputKind, LEFT_BUTTON, PointerDevice};
use rdil_ui::keys::*;
use rdil_ui::popup::top_frame;
use rdil_ui::{Component, Ctx, Cx, ItemId, Rect};

fn opts() -> ScreenOptions {
    ScreenOptions { width: 400.0, height: 500.0, scale: 1.0, ..Default::default() }
}

fn screen<T: Component>() -> Screen<T> {
    Screen::with(opts())
}

/// A probe function, then four frames (DIL's `run`).
fn run<T: Component>(s: &mut Screen<T>, f: fn(&mut T, &mut Cx, &Ctx, &mut NoUp)) {
    s.call_with(|k, cx, c| f(k, cx, c, &mut NoUp));
    s.frames(4);
}

/// DIL's press / move / release with the mouse: the event, then the frame that routes it.
fn mouse<T: Component>(s: &mut Screen<T>, kind: InputKind, x: f32, y: f32) {
    s.input(kind, 0, x, y, PointerDevice::Mouse, LEFT_BUTTON);
    s.frame();
}

fn key<T: Component>(s: &mut Screen<T>, code: i32) {
    s.key(code, 0, "");
}

fn tag(what: char, i: usize) -> String {
    format!("{what}{i} ")
}

rdil_test!(Ctl1112, a_press_let_go_off_a_button_is_canceled, {
    for i in 0..8 {
        let mut s = screen::<Ctl1112Buttons>();
        s.frames(4);
        let y = i as f32 * 50.0 + 25.0;
        // Sideways is a Switch's own drag (which is released, and toggles): it is left
        // downwards.
        let (ox, oy) = if i == 3 { (100.0, 475.0) } else { (300.0, y) };
        mouse(&mut s, InputKind::Press, 100.0, y);
        s.frames(2);
        mouse(&mut s, InputKind::Move, ox, oy);
        s.frames(2);
        mouse(&mut s, InputKind::Release, ox, oy);
        s.frames(4);
        expect_compare!(s.log().to_string(), tag('x', i)); // "r<i> ": released, though the press had left
    }
});

rdil_test!(Ctl1112, a_release_is_where_the_pointer_is, {
    let mut s = screen::<Ctl1112Buttons>();
    s.frames(4);
    // Off the button and let go back over it, with no move saying so first.
    mouse(&mut s, InputKind::Press, 100.0, 25.0);
    s.frames(2);
    mouse(&mut s, InputKind::Move, 300.0, 25.0);
    s.frames(2);
    expect_compare!(s.held(), false);
    mouse(&mut s, InputKind::Release, 100.0, 25.0);
    s.frames(4);
    expect_compare!(s.log(), "r0 c0 "); // "x0 c0 ": canceled, and clicked all the same
});

rdil_test!(Ctl1112, a_button_disabled_under_the_finger_lets_go, {
    let mut s = screen::<Ctl1112Buttons>();
    s.frames(4);
    mouse(&mut s, InputKind::Press, 100.0, 25.0);
    s.frames(2);
    expect_compare!(s.held(), true);
    s.call_with(|k, cx, c| k.fn_disable(cx, c, &mut NoUp, 0));
    s.frames(4);
    expect_compare!(s.held(), false);
    expect_compare!(s.log(), "x0 ");
    mouse(&mut s, InputKind::Release, 100.0, 25.0);
    s.frames(4);
    expect_compare!(s.log(), "x0 "); // "r0 c0 ": a disabled button clicked
});

rdil_test!(Ctl1112, a_delay_button_disabled_under_the_finger_does_not_activate, {
    let mut s = screen::<Ctl1112Buttons>();
    s.frames(4);
    mouse(&mut s, InputKind::Press, 100.0, 375.0);
    s.advance(100);
    expect_compare!(s.delay_held(), true);
    s.call_with(|k, cx, c| k.fn_disable(cx, c, &mut NoUp, 7));
    s.advance(800);
    expect_compare!(s.delay_held(), false);
    expect_compare!(s.delay_progress(), 0.0);
    expect_compare!(s.log(), "x7 "); // "A7 ": activated while disabled
});

rdil_test!(Ctl1112, a_spin_box_takes_no_more_digits_than_its_range, {
    let mut s = screen::<Ctl1112Spin>();
    s.frames(4);
    run(&mut s, |k, cx, c, up| k.fn_focus_it(cx, c, up));
    s.key(Key_A, ControlModifier, "");
    s.key('1' as i32, 0, "1");
    s.key('2' as i32, 0, "2");
    s.key('0' as i32, 0, "0"); // refused: 0..99
    s.key('E' as i32, 0, "e"); // and no exponent
    key(&mut s, Key_Return);
    s.frames(4);
    expect_compare!(s.value(), 12); // 99: "120" was typed and clamped
});

rdil_test!(Ctl1112, a_drawer_that_is_not_interactive_is_the_apps_to_shut, {
    let mut s = screen::<Ctl1112Drawer>();
    s.frames(4);
    run(&mut s, |k, cx, c, up| k.fn_freeze(cx, c, up));
    run(&mut s, |k, cx, c, up| k.fn_open(cx, c, up));
    s.advance(600);
    expect_compare!(s.up(), true);
    mouse(&mut s, InputKind::Press, 320.0, 420.0);
    s.frames(2);
    mouse(&mut s, InputKind::Release, 320.0, 420.0);
    s.advance(600);
    expect_compare!(s.up(), true); // false: the press beside it shut it
    key(&mut s, Key_Escape);
    s.advance(600);
    expect_compare!(s.up(), true);
    run(&mut s, |k, cx, c, up| k.fn_close(cx, c, up));
    s.advance(600);
    expect_compare!(s.up(), false);
});

rdil_test!(Ctl1112, an_interactive_drawer_is_shut_by_a_press_beside_it, {
    let mut s = screen::<Ctl1112Drawer>();
    s.frames(4);
    run(&mut s, |k, cx, c, up| k.fn_open(cx, c, up));
    s.advance(600);
    mouse(&mut s, InputKind::Press, 320.0, 420.0);
    s.frames(2);
    mouse(&mut s, InputKind::Release, 320.0, 420.0);
    s.advance(600);
    expect_compare!(s.up(), false);
    run(&mut s, |k, cx, c, up| k.fn_open(cx, c, up));
    s.advance(600);
    key(&mut s, Key_Escape);
    s.advance(600);
    expect_compare!(s.up(), false);
});

rdil_test!(Ctl1112, a_drawers_signals_come_in_pairs, {
    let mut s = screen::<Ctl1112Drawer>();
    s.frames(4);
    run(&mut s, |k, cx, c, up| k.fn_open_close(cx, c, up));
    s.advance(600);
    expect_compare!(s.log(), "s h C "); // "s ": and no aboutToShow from then on
    run(&mut s, |k, cx, c, up| k.fn_clear(cx, c, up));
    run(&mut s, |k, cx, c, up| k.fn_open(cx, c, up));
    s.advance(600);
    expect_compare!(s.log(), "s O ");
    run(&mut s, |k, cx, c, up| k.fn_clear(cx, c, up));
    // Sent back in before it had moved: it says closed() too here, which DIL does not --
    // it never was shut.
    run(&mut s, |k, cx, c, up| k.fn_close_open(cx, c, up));
    s.advance(600);
    expect_compare!(s.log(), "h s O "); // "h "
    expect_compare!(s.up(), true);
    run(&mut s, |k, cx, c, up| k.fn_clear(cx, c, up));
    run(&mut s, |k, cx, c, up| k.fn_close(cx, c, up));
    s.advance(600);
    expect_compare!(s.log(), "h C ");
});

rdil_test!(Ctl1112, a_tumbler_takes_no_row_that_is_not_there, {
    let mut s = screen::<Ctl1112Tumbler>();
    s.advance(300);
    s.call_with(|k, cx, c| k.fn_ring_put(cx, c, &mut NoUp, 2));
    s.advance(700);
    expect_compare!(s.ring_cur(), 2);
    s.call_with(|k, cx, c| k.fn_ring_put(cx, c, &mut NoUp, -1));
    s.advance(700);
    expect_compare!(s.ring_cur(), 2); // 5: round the ring to the last
    s.call_with(|k, cx, c| k.fn_ring_put(cx, c, &mut NoUp, 9));
    s.advance(700);
    expect_compare!(s.ring_cur(), 2);
    s.call_with(|k, cx, c| k.fn_put(cx, c, &mut NoUp, -1));
    s.advance(700);
    expect_compare!(s.cur(), 0); // -1, and no row shown as current
});

rdil_test!(Ctl1112, a_tumbler_keeps_its_row_as_wrap_comes_on, {
    let mut s = screen::<Ctl1112Tumbler>();
    s.advance(300);
    s.call_with(|k, cx, c| k.fn_put(cx, c, &mut NoUp, 4));
    s.advance(700);
    expect_compare!(s.cur(), 4);
    run(&mut s, |k, cx, c, up| k.fn_widen(cx, c, up));
    s.advance(700);
    expect_compare!(s.cur(), 4); // 0
    key(&mut s, Key_Down);
    s.advance(700);
    expect_compare!(s.cur(), 4); // no focus: the key is not its
});

rdil_test!(Ctl1112, a_popup_takes_its_padding_side_by_side, {
    let mut s = screen::<Ctl1112PopupPads>();
    s.frames(4);
    run(&mut s, |k, cx, c, up| k.fn_open(cx, c, up));
    expect_compare!(s.lp(), 0.0); // 12: only `padding` existed
    expect_compare!(s.tp(), 8.0);
    expect_compare!(s.pw(), 100.0); // 124
    expect_compare!(s.ph(), 56.0); // 64
    // One side over the set (20 + 100 + 12), and `padding` alone still all round.
    expect_compare!(s.ow(), 132.0);
    expect_compare!(s.oh(), 64.0);
    expect_compare!(s.qw(), 124.0);
    expect_compare!(s.qr(), 12.0);
    // Where the content starts, whatever margin places the popups: the first dp across
    // that reaches it is 12 further in with the sides padded.
    let first = |s: &mut Screen<Ctl1112PopupPads>, y: f32, count: fn(&Screen<Ctl1112PopupPads>) -> i32| {
        for x in 0..80 {
            let before = count(s);
            mouse(s, InputKind::Press, x as f32 + 0.5, y);
            s.frames(2);
            mouse(s, InputKind::Release, x as f32 + 0.5, y);
            s.frames(2);
            if count(s) != before {
                return x;
            }
        }
        -1
    };
    let bare = first(&mut s, 30.0, |s| s.hits());
    let padded = first(&mut s, 330.0, |s| s.plain_hits());
    expect!(bare >= 0);
    expect_compare!(padded - bare, 12); // 0: both inset by 12
});

// Review 2026-11-13c: a modal Dialog has the keyboard while it is up. Tab went to the page
// behind it (the field under it took what was typed) and never to its own buttons.
rdil_test!(Ctl1113, a_dialog_keeps_the_keyboard_while_it_is_up, {
    let mut s = screen::<Ctl1113Keys>();
    key(&mut s, Key_Tab);
    s.frames(3);
    verify!(s.first_has());
    run(&mut s, |k, cx, c, up| k.fn_open_dialog(cx, c, up));
    s.frames(30);
    verify!(s.dialog_up());
    for _ in 0..3 {
        key(&mut s, Key_Tab);
        s.frames(3);
        verify!(!s.under_has()); // true after the first Tab
        s.type_text("z");
        s.frames(3);
    }
    compare!(s.typed(), ""); // "zz"
    // Its own buttons are what Tab reaches: one of them takes Space.
    s.key(Key_Space, 0, " ");
    s.frames(30);
    verify!(!s.dialog_up());
    verify!(s.log() == "accepted " || s.log() == "rejected ");
    // ...and the page has its keys back, where they were.
    verify!(s.first_has());
});

// Review 2026-11-17: a mnemonic presses only the button it marks.
rdil_test!(Ctl1117, a_dialog_mnemonic_presses_only_its_button, {
    let mut s = screen::<Ctl1117Mnemonic>();
    run(&mut s, |k, cx, c, up| k.fn_open_dialog(cx, c, up));
    s.frames(30);
    verify!(s.dialog_up());
    s.type_text("z");
    s.frames(3);
    verify!(s.dialog_up());
    compare!(s.log(), "");
    s.key('K' as i32, AltModifier, ""); // "Keep" marks no letter
    s.frames(3);
    verify!(s.dialog_up());
    compare!(s.log(), "");
    s.key('D' as i32, AltModifier, ""); // "&Delete"
    s.frames(30);
    // The Mac has no mnemonics (Option+letter types): nothing is pressed there
    // (dialog.dil's dil_mnemonicKey; R12).
    if rdil_ui::keys::HOST_IS_MAC {
        verify!(s.dialog_up());
        compare!(s.log(), "");
        return;
    }
    verify!(!s.dialog_up());
    compare!(s.log(), "accepted ");
});

// 2026-11-24: Shift+Enter answers as Enter only where the dialog sets dil_shiftEnter.
rdil_test!(Ctl1124, shift_enter_answers_only_where_the_dialog_takes_it, {
    let mut s = screen::<Ctl1117Mnemonic>();
    run(&mut s, |k, cx, c, up| k.fn_open_dialog(cx, c, up));
    s.frames(30);
    verify!(s.dialog_up());
    s.key(Key_Return, ShiftModifier, "");
    s.frames(30);
    verify!(s.dialog_up()); // off: Shift+Enter is not Enter
    compare!(s.log(), "");
    run(&mut s, |k, cx, c, up| k.fn_allow_shift_enter(cx, c, up));
    s.frames(2);
    s.key(Key_Return, ShiftModifier, "");
    s.frames(30);
    verify!(!s.dialog_up());
    compare!(s.log(), "accepted ");
});

// Review 2026-11-20: Alt let go where the dialog does not hear it left the underlines up.
// The app losing the foreground takes them away, and so does a key without Alt.
rdil_test!(Ctl1120, a_dialogs_alt_underlines_go_when_alt_is_let_go_elsewhere, {
    use rdil_ui::screen::app::{State, set_state};
    let mut s = screen::<Ctl1117Mnemonic>();
    run(&mut s, |k, cx, c, up| k.fn_open_dialog(cx, c, up));
    s.frames(30);
    verify!(s.dialog_up());
    s.key_down(Key_Alt, AltModifier, "");
    s.frames(2);
    verify!(s.alt_shown());
    set_state(s.cx(), State::Inactive); // Alt+Tab: the release goes elsewhere
    s.frames(2);
    verify!(!s.alt_shown());
    set_state(s.cx(), State::Active);
    s.frames(2);
    s.key_down(Key_Alt, AltModifier, "");
    s.frames(2);
    verify!(s.alt_shown());
    key(&mut s, Key_Right); // a key, Alt no longer held
    s.frames(2);
    verify!(!s.alt_shown());
    verify!(s.dialog_up());
});

// The same for a Drawer that is out -- and once it is shut the keys are the page's again,
// though its layer stays up for the strip along the edge.
rdil_test!(Ctl1113, a_drawer_keeps_the_keyboard_only_while_it_is_out, {
    let mut s = screen::<Ctl1113Keys>();
    key(&mut s, Key_Tab);
    s.frames(3);
    run(&mut s, |k, cx, c, up| k.fn_open_drawer(cx, c, up));
    s.frames(60);
    verify!(s.drawer_up());
    key(&mut s, Key_Tab);
    s.frames(3);
    verify!(!s.under_has()); // the page's next stop took it
    s.key(Key_Space, 0, " ");
    s.frames(10);
    compare!(s.log(), "in ");
    run(&mut s, |k, cx, c, up| k.fn_close_drawer(cx, c, up));
    s.frames(60);
    verify!(!s.drawer_up());
    run(&mut s, |k, cx, c, up| k.fn_clear(cx, c, up));
    key(&mut s, Key_Tab);
    s.frames(3);
    verify!(s.under_has()); // the page's again
    s.key(Key_Space, 0, " ");
    s.frames(10);
    compare!(s.log(), ""); // not the drawer's button
});

// A RoundButton's and a DelayButton's focus is the Button's inside.
rdil_test!(Ctl1113, a_button_that_holds_a_button_has_its_focus, {
    let mut s = screen::<Ctl1113Keys>();
    run(&mut s, |k, cx, c, up| k.fn_force_round(cx, c, up));
    verify!(s.round_has());
    s.key(Key_Space, 0, " ");
    s.frames(10);
    compare!(s.log(), "round "); // ""
    run(&mut s, |k, cx, c, up| k.fn_focus_delay(cx, c, up));
    verify!(s.delay_has());
    verify!(!s.round_has());
    // Brought by Tab, it says so too.
    let mut t = screen::<Ctl1113Keys>();
    let (mut round, mut delay) = (false, false);
    for _ in 0..8 {
        key(&mut t, Key_Tab);
        t.frames(3);
        round = round || t.round_has(); // never
        delay = delay || t.delay_has();
    }
    verify!(round);
    verify!(delay);
});

// Review 2026-11-13c: a TabBar has the focus while one of its tabs does, and asked for the
// focus itself hands it to its current tab.
rdil_test!(Ctl1113, a_tab_bar_has_the_focus_its_tabs_have, {
    {
        let mut s = screen::<Ctl1113TabFocus>();
        verify!(!s.bar_has());
        key(&mut s, Key_Tab); // the button before it
        s.frames(3);
        verify!(!s.bar_has());
        key(&mut s, Key_Tab);
        s.frames(3);
        compare!(s.tab_has(), 0);
        verify!(s.bar_has()); // false
        // The arrows walk the tabs; Tab leaves the bar, which is one stop (controls
        // review 2026-12-25d: each tab was a stop of its own).
        key(&mut s, Key_Right);
        s.frames(3);
        compare!(s.tab_has(), 1);
        verify!(s.bar_has());
        key(&mut s, Key_Tab);
        s.frames(3);
        compare!(s.tab_has(), -1);
        verify!(!s.bar_has());
    }
    {
        let mut s = screen::<Ctl1113TabFocus>();
        run(&mut s, |k, cx, c, up| k.fn_third(cx, c, up));
        run(&mut s, |k, cx, c, up| k.fn_force_bar(cx, c, up));
        compare!(s.tab_has(), 2); // -1: the bar kept it, and no key did anything
        verify!(s.bar_has());
    }
    {
        let mut s = screen::<Ctl1113TabFocus>();
        run(&mut s, |k, cx, c, up| k.fn_focus_bar(cx, c, up));
        compare!(s.tab_has(), 0);
        verify!(s.bar_has());
    }
});

// ...and a Tumbler with the keyboard shows it.
#[cfg(feature = "grab")]
rdil_test!(Ctl1113, a_tumbler_shows_the_keyboard_focus, {
    let mut s = screen::<Ctl1113TabFocus>();
    s.frames(3);
    let before = s.grab();
    run(&mut s, |k, cx, c, up| k.fn_force_tum(cx, c, up));
    s.frames(20);
    verify!(s.tum_shows());
    let after = s.grab();
    verify!(before.ok() && after.ok() && before.rgba.len() == after.rgba.len());
    let changed = before.rgba.chunks(4).zip(after.rgba.chunks(4)).filter(|(a, b)| a[..3] != b[..3]).count();
    verify!(changed > 100); // 0: nothing on the screen said so
});

// A shut ComboBox holds no rows; open, it has them all, the current one in view.
rdil_test!(Ctl1113, a_combo_box_makes_its_rows_as_it_opens, {
    let mut s = screen::<Ctl1113ComboRows>();
    s.frames(5);
    compare!(s.at(), 100);
    compare!(s.rows(), 0); // 120: a row for each entry, shut
    run(&mut s, |k, cx, c, up| k.fn_open(cx, c, up));
    s.frames(20);
    verify!(s.up());
    compare!(s.rows(), 120);
    // The list opened scrolled to the current row: a tap in the middle of it picks a row
    // near that one, not one of the first few.
    let list = top_frame(s.cx());
    verify!(list.h > 100.0);
    s.tap_at(list.x + list.w * 0.5, list.y + list.h * 0.5);
    s.frames(20);
    verify!(!s.up());
    compare!(s.picked(), s.at());
    verify2!(s.at() >= 92 && s.at() <= 108 && s.at() != 100, format!("picked row {}", s.at()));
    compare!(s.rows(), 0);
    // Shut from the program with the list up: the rows go with it.
    run(&mut s, |k, cx, c, up| k.fn_open(cx, c, up));
    s.frames(10);
    compare!(s.rows(), 120);
    run(&mut s, |k, cx, c, up| k.fn_close(cx, c, up));
    s.frames(10);
    compare!(s.rows(), 0);
});

fn first_editor(cx: &Cx, it: Option<ItemId>) -> Option<ItemId> {
    let it = it?;
    if cx.tree.text_input(it).is_some() {
        return Some(it);
    }
    (0..).map_while(|i| cx.tree.child_at(it, i)).find_map(|k| first_editor(cx, Some(k)))
}

fn drawn(r: Rect) -> Rect {
    Rect { x: r.x * 1.5, y: r.y * 1.5, w: r.w * 1.5, h: r.h * 1.5 }
}

fn near(a: f32, b: f32) -> bool {
    a > b - 1.5 && a < b + 1.5
}

fn scaled_screen() -> Screen<Ctl1113gScaled> {
    Screen::with(ScreenOptions { width: 600.0, height: 700.0, ..opts() })
}

// Review 2026-11-13g: popups and the caret of controls in a scaled holder are where the
// controls are drawn.
rdil_test!(Ctl1113g, what_a_control_in_a_scaled_holder_opens_is_beside_it, {
    let mut s = scaled_screen();
    s.frames(5);
    // The combo box: a press where it is drawn opens its list under it, as wide as it is
    // drawn; a press on it again shuts the list and no more.
    let cb = drawn(s.rect("#cb"));
    s.tap_at(cb.x + cb.w * 0.5, cb.y + cb.h * 0.5);
    s.frames(30);
    verify!(s.list_up());
    let list = top_frame(s.cx());
    verify2!(near(list.x, cb.x) && near(list.w, cb.w), format!("the list is under the box: x {}, {} wide", list.x, list.w));
    verify2!(list.y > cb.y + cb.h - 1.5 && list.y < cb.y + cb.h + 24.0, format!("...just below it: y {}", list.y));
    s.tap_at(cb.x + cb.w * 0.5, cb.y + cb.h * 0.5);
    s.frames(30);
    verify2!(!s.list_up(), "a press on the box shuts its list, and does not open it again");
    // The menu under its button.
    let mb = drawn(s.rect("#mb"));
    run(&mut s, |k, cx, c, up| k.fn_pop_menu(cx, c, up));
    s.frames(30);
    let menu = top_frame(s.cx());
    verify2!(near(menu.x, mb.x) && menu.y > mb.y + mb.h - 1.5 && menu.y < mb.y + mb.h + 24.0, format!("the menu is under its button: {}, {}", menu.x, menu.y));
    key(&mut s, Key_Escape);
    s.frames(30);
    // mapToGlobal says where the button is drawn, and mapFromGlobal brings a point of the
    // screen back into its own lengths.
    run(&mut s, |k, cx, c, up| k.fn_where(cx, c, up));
    verify2!(near(s.gx() as f32, mb.x) && near(s.gy() as f32, mb.y), format!("mapToGlobal: {}, {}", s.gx(), s.gy()));
    verify2!(near(s.lx() as f32, 10.0) && near(s.ly() as f32, 20.0), format!("mapFromGlobal: {}, {}", s.lx(), s.ly()));
    // The caret an input method puts its list beside.
    let tf = drawn(s.rect("#tf"));
    s.tap_at(tf.x + tf.w * 0.5, tf.y + tf.h * 0.5);
    s.frames(10);
    let tfi = s.find("#tf").item();
    let editor = first_editor(s.cx(), tfi);
    verify!(editor.is_some());
    let Some(editor) = editor else { return };
    let caret = s.cx().tree.ime_caret_rect(editor);
    verify2!(caret.x >= tf.x && caret.x <= tf.x + tf.w && caret.y >= tf.y && caret.y + caret.h <= tf.y + tf.h + 1.0, format!("the caret is inside the field as drawn: {}, {}", caret.x, caret.y));
});

// ...and so are a field's selection handles: a long press on a word of the field as drawn
// selects it, and its end handle is held where it is drawn.
rdil_test!(Ctl1113g, selection_handles_in_a_scaled_holder_are_where_they_are_drawn, {
    let mut s = scaled_screen();
    s.frames(5);
    let tfi = s.find("#tf").item();
    let editor = first_editor(s.cx(), tfi);
    verify!(editor.is_some());
    let Some(editor) = editor else { return };
    if let Some(e) = s.cx().tree.text_input_mut(editor) {
        e.set_text("hello wide world");
    }
    s.frames(3);
    // A long press on the first word, where the field is drawn.
    let f = {
        let t = &s.cx().tree;
        t.drawn(editor, t.frame(editor))
    };
    s.press(1, f.x + 8.0, f.y + f.h * 0.5);
    s.frames(70);
    s.release(1, f.x + 8.0, f.y + f.h * 0.5);
    s.frames(3);
    let (shown, a, b) = s.cx().tree.text_input(editor).map_or((false, -1, -1), |e| (e.handles_shown(), e.selection_start(), e.selection_end()));
    verify2!(shown && a == 0 && b == 5, format!("a long press selects the word: {a}..{b}"));
    // Its end handle, held where it is drawn and taken to the right.
    let h = {
        let t = &s.cx().tree;
        t.drawn(editor, t.text_handle_rect(editor, 1))
    };
    verify!(h.w > 0.0);
    let (hx, hy) = (h.x + h.w * 0.5, h.y + h.h * 0.5);
    s.press(1, hx, hy);
    for k in 1..=10 {
        s.pointer_move(1, hx + 6.0 * k as f32, hy);
    }
    s.release(1, hx + 60.0, hy);
    s.frames(3);
    let (a, b) = s.cx().tree.text_input(editor).map_or((-1, -1), |e| (e.selection_start(), e.selection_end()));
    verify2!(a == 0 && b > 5, format!("the handle takes the selection's end with it: {b}"));
});

// Review 2026-11-13g: a DropArea takes a drag where it shows.
rdil_test!(Ctl1113g, a_drop_area_takes_a_drag_where_it_shows, {
    let mut s = screen::<Ctl1113gDrop>();
    s.frames(5);
    s.call_with(|k, cx, c| k.fn_scroll_to(cx, c, &mut NoUp, 40.0));
    s.frames(90); // the list's area: 100..160 down the screen, cut off above 140 by the bar
    // The chip's corner is what is over an area. Taken in hand, and from then on moved by
    // what brings that corner to (x, y).
    let (mut px, mut py) = (19.0f32, 19.0f32);
    s.input(InputKind::Press, 1, px, py, PointerDevice::Mouse, LEFT_BUTTON);
    s.frame();
    let mut move_by = |s: &mut Screen<Ctl1113gDrop>, dx: f32, dy: f32| {
        for k in 1..=8 {
            s.input(InputKind::Move, 1, px + dx * k as f32 / 8.0, py + dy * k as f32 / 8.0, PointerDevice::Mouse, LEFT_BUTTON);
            s.frame();
        }
        px += dx;
        py += dy;
        s.frames(3);
    };
    move_by(&mut s, 10.0, 40.0);
    let to = |s: &Screen<Ctl1113gDrop>, x: f32, y: f32| (x - s.chip_x() as f32, y - s.chip_y() as f32);
    let (dx, dy) = to(&s, 32.0, 120.0);
    move_by(&mut s, dx, dy);
    verify2!(!s.over_list(), "over the bar, where the list's area is cut off, the drag is over nothing");
    let (dx, dy) = to(&s, 32.0, 150.0);
    move_by(&mut s, dx, dy);
    verify2!(s.over_list(), "over the strip of it that shows, it is over the area");
    // The scaled area: written at 210..250 x 160..200, drawn at 220..300 x 170..250.
    let (dx, dy) = to(&s, 280.0, 230.0);
    move_by(&mut s, dx, dy);
    verify2!(s.over_scaled(), "on the scaled area as drawn");
    let (dx, dy) = to(&s, 215.0, 165.0);
    move_by(&mut s, dx, dy);
    verify2!(!s.over_scaled(), "where it would be unscaled, and is not drawn");
    let (dx, dy) = to(&s, 32.0, 120.0);
    move_by(&mut s, dx, dy);
    drop(move_by);
    s.input(InputKind::Release, 1, px, py, PointerDevice::Mouse, LEFT_BUTTON);
    s.frame();
    s.frames(5);
    compare!(s.dropped(), 0); // let go over the bar: 1, into the hidden part
});

rdil_test_main!();
