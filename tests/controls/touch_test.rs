//! Two fingers on the controls, Space and the pointer on one button, and a SwipeDelegate
//! and a SpinBox given room (DIL's tests/controls-core/touch_1115_probe_dtest.cpp), against
//! screens/touch-1115-probe.dil: the second controls review of 2026-11-15. What
//! controls do was recorded.

use rdil_test::screen::{Screen, ScreenOptions};
use rdil_test::{expect, expect_compare, rdil_test, rdil_test_main};
use rdil_test_controls::style::theme::Theme;
use rdil_test_controls::style::touch_1115_probe::Ctl1115Touch;
use rdil_ui::generated::NoUp;
use rdil_ui::input::{InputKind, LEFT_BUTTON, PointerDevice};
use rdil_ui::keys::Key_Space;

type C = Ctl1115Touch;

struct Run {
    s: Screen<C>,
}

impl Run {
    fn new() -> Run {
        rdil_test_controls::install_font();
        let mut s: Screen<C> = Screen::with(ScreenOptions { width: 800.0, height: 860.0, scale: 1.0, ..Default::default() });
        s.frames(3);
        Run { s }
    }
    fn at(&mut self, sel: &str, fx: f32, fy: f32) -> (f32, f32) {
        let r = self.s.rect(sel);
        (r.x + r.w * fx, r.y + r.h * fy)
    }
    /// What the page says, and its log emptied for the next step.
    fn take(&mut self) -> String {
        let mut st = String::new();
        self.s.call_with(|k, cx, c| {
            st = k.fn_state(cx, c);
            k.fn_clear(cx, c, &mut NoUp);
        });
        st
    }
    /// A mouse button, and the frame that routes it (DIL's press(0, x, y, Mouse)).
    fn mouse(&mut self, kind: InputKind, x: f32, y: f32) {
        self.s.input(kind, 0, x, y, PointerDevice::Mouse, LEFT_BUTTON);
        self.s.frame();
    }
}

// A button held by one finger is still what lies there for the next.
rdil_test!(Ctl1115Touch, a_second_finger_on_a_held_button_goes_nowhere, {
    let mut r = Run::new();
    let (a, a2) = (r.at("#b1", 0.5, 0.5), r.at("#b1", 0.2, 0.5));
    // The second finger comes and goes while the first holds.
    r.s.press(1, a.0, a.1);
    r.s.press(2, a2.0, a2.1);
    r.s.release(2, a2.0, a2.1);
    expect_compare!(r.take(), "P0- sl:0- ");
    r.s.release(1, a.0, a.1);
    expect_compare!(r.take(), "-1- sl:0- 1r1t1c");
    r.s.advance(700);
    // The first lifts first: its click, and the second's lift says nothing.
    r.s.press(1, a.0, a.1);
    r.s.press(2, a2.0, a2.1);
    r.s.release(1, a.0, a.1);
    expect_compare!(r.take(), "-0- sl:0- 1r1t1c");
    r.s.release(2, a2.0, a2.1);
    expect_compare!(r.take(), "-0- sl:0- ");
});

// ...and so is a slider being dragged, and a dial.
rdil_test!(Ctl1115Touch, a_second_finger_on_a_dragged_slider_goes_nowhere, {
    let mut r = Run::new();
    let (l1, l2, l3) = (r.at("#sl", 0.25, 0.5), r.at("#sl", 0.75, 0.5), r.at("#sl", 0.5, 0.5));
    r.s.press(1, l1.0, l1.1);
    r.s.pointer_move(1, l3.0, l3.1);
    expect_compare!(r.take(), "-0- sl:50P m");
    r.s.press(2, l2.0, l2.1);
    r.s.pointer_move(2, l1.0, l1.1);
    r.s.release(2, l1.0, l1.1);
    expect_compare!(r.take(), "-0- sl:50P ");
    r.s.pointer_move(1, l2.0, l2.1);
    r.s.release(1, l2.0, l2.1);
    let end = r.take();
    expect!(!end.contains('['));
    expect!(!end.contains('P'));
    expect!(end.contains('m'));
    let (d1, d2) = (r.at("#dl", 0.2, 0.5), r.at("#dl", 0.8, 0.5));
    r.s.press(1, d1.0, d1.1);
    r.s.press(2, d2.0, d2.1);
    r.s.release(2, d2.0, d2.1);
    r.s.release(1, d1.0, d1.1);
    expect!(!r.take().contains('['));
});

// What is not held is not covered: a finger each presses two buttons, and a second
// finger beside a held button taps what is there.
rdil_test!(Ctl1115Touch, a_finger_each_still_presses_two_things, {
    let mut r = Run::new();
    let (a, b) = (r.at("#b1", 0.5, 0.5), r.at("#b2", 0.5, 0.5));
    r.s.press(1, a.0, a.1);
    r.s.press(2, b.0, b.1);
    expect_compare!(r.take(), "P0P sl:0- ");
    r.s.release(1, a.0, a.1);
    r.s.release(2, b.0, b.1);
    expect_compare!(r.take(), "-1- sl:0- 1r1t1c2r2c");
    r.s.advance(700);
    r.s.press(1, a.0, a.1);
    r.s.press(2, 700.0, 400.0);
    r.s.release(2, 700.0, 400.0);
    expect_compare!(r.take(), "P1- sl:0- [p][c]");
    r.s.release(1, a.0, a.1);
    expect_compare!(r.take(), "-0- sl:0- 1r1t1c");
});

// The one thing under a busy area that still hears the second finger: a pinch.
rdil_test!(Ctl1115Touch, a_pinch_under_a_held_area_still_gets_its_second_finger, {
    let mut r = Run::new();
    let (p1, p2) = (r.at("#canvas", 0.3, 0.5), r.at("#canvas", 0.7, 0.5));
    r.s.press(1, p1.0, p1.1);
    r.s.press(2, p2.0, p2.1);
    for i in 1..=8 {
        r.s.pointer_move(1, p1.0 - 6.0 * i as f32, p1.1);
        r.s.pointer_move(2, p2.0 + 6.0 * i as f32, p2.1);
    }
    let mut pinching = false;
    r.s.call_with(|k, cx, c| pinching = k.fn_pinching(cx, c));
    expect!(pinching);
    r.s.release(1, p1.0 - 48.0, p1.1);
    r.s.release(2, p2.0 + 48.0, p2.1);
    let end = r.take();
    expect!(end.contains('Z'));
    expect!(!end.contains('[')); // and the page behind heard none of it
});

// A press made two ways at once is one press.
rdil_test!(Ctl1115Touch, space_and_the_pointer_together_are_one_click, {
    let mut r = Run::new();
    let a = r.at("#b1", 0.5, 0.5);
    r.s.call_with(|k, cx, c| k.fn_focus_one(cx, c, &mut NoUp));
    r.mouse(InputKind::Press, a.0, a.1);
    r.s.key_down(Key_Space, 0, " ");
    r.s.key_up(Key_Space, 0, " ");
    r.s.frames(2);
    expect_compare!(r.take(), "-1- sl:0- 1r1t1c");
    r.mouse(InputKind::Release, a.0, a.1);
    r.s.frames(2);
    expect_compare!(r.take(), "-1- sl:0- 1x");
    r.s.advance(700);
    // The other way round: Space held, the mouse clicks, Space let go.
    r.s.key_down(Key_Space, 0, " ");
    r.mouse(InputKind::Press, a.0, a.1);
    r.mouse(InputKind::Release, a.0, a.1);
    r.s.frames(2);
    expect_compare!(r.take(), "-0- sl:0- 1r1t1c");
    r.s.key_up(Key_Space, 0, " ");
    r.s.frames(2);
    expect_compare!(r.take(), "-0- sl:0- ");
    r.s.advance(700);
    // And the press after it is an ordinary one again.
    r.mouse(InputKind::Press, a.0, a.1);
    r.mouse(InputKind::Release, a.0, a.1);
    r.s.frames(2);
    expect_compare!(r.take(), "-1- sl:0- 1r1t1c");
});

// A SwipeDelegate's row is as tall as the control.
rdil_test!(Ctl1115Touch, a_swipe_delegate_given_a_height_fills_it, {
    let mut r = Run::new();
    let (natural, natural_row) = (r.s.rect("#natural"), r.s.rect("#natural ItemDelegate"));
    let (tall, tall_in) = (r.s.rect("#tall"), r.s.rect("#tallIn"));
    let (given, given_row) = (r.s.rect("#given"), r.s.rect("#given ItemDelegate"));
    let touch = Theme::touch_target(r.s.cx()) as f32;
    expect_compare!(natural.h, touch);
    expect_compare!(natural_row.h, natural.h);
    expect_compare!(tall.h, 70.0); // as tall as what it was given to hold
    expect_compare!(tall_in.h, 70.0);
    expect_compare!(given.h, 80.0);
    expect_compare!(given_row.h, 80.0);
    expect_compare!(given_row.y, given.y);
});

// A SpinBox's - and + are at its two ends however wide it is.
rdil_test!(Ctl1115Touch, a_wide_spin_box_keeps_its_buttons_at_its_ends, {
    let mut r = Run::new();
    let nat = r.s.rect("#spinNatural");
    let (nat_down, nat_up) = (r.s.rect("#spinNatural Button:nth(0)"), r.s.rect("#spinNatural Button:nth(1)"));
    let nat_field = r.s.rect("#spinNatural TextInput");
    let touch = Theme::touch_target(r.s.cx()) as f32;
    expect_compare!(nat_down.x, nat.x);
    expect_compare!(nat_up.x + nat_up.w, nat.x + nat.w);
    expect_compare!(nat.w, nat_down.w + nat_field.w + nat_up.w);
    expect_compare!(nat_field.w, touch); // one digit: the least a number's room is
    let wide = r.s.rect("#spinWide");
    let (down, up) = (r.s.rect("#spinWide Button:nth(0)"), r.s.rect("#spinWide Button:nth(1)"));
    let field = r.s.rect("#spinWide TextInput");
    expect_compare!(wide.w, 320.0);
    expect_compare!(down.x, wide.x);
    expect_compare!(up.x + up.w, wide.x + wide.w);
    expect_compare!(down.w, nat_down.w); // the buttons are what they were
    expect_compare!(field.x, down.x + down.w); // and the number has the rest
    expect_compare!(field.w, wide.w - down.w - up.w);
    // A tap just inside either end steps it, and none reaches the page.
    r.take();
    let spun = |r: &mut Run| {
        let mut v = 0;
        r.s.call_with(|k, cx, c| v = k.fn_spun(cx, c));
        v
    };
    r.s.tap_at(wide.x + 6.0, wide.y + wide.h * 0.5);
    r.s.advance(700);
    expect_compare!(spun(&mut r), 4);
    r.s.tap_at(wide.x + wide.w - 6.0, wide.y + wide.h * 0.5);
    r.s.advance(700);
    expect_compare!(spun(&mut r), 5);
    expect!(!r.take().contains('['));
});

// Two windows, each with its tree: a cancel in one leaves what a finger holds in the other
// (review 2026-11-16). In rdil each Screen has its own context, its own table of held
// pointers; this holds that it stays so.
rdil_test!(Ctl1115Touch, a_cancel_in_one_window_leaves_what_another_holds, {
    let mut a = Run::new();
    let mut b = Run::new();
    let (p, q) = (a.at("#b2", 0.5, 0.5), b.at("#b2", 0.5, 0.5));
    a.s.press(1, p.0, p.1);
    b.s.cancel_input(); // nothing of b's is held
    a.s.frames(2);
    a.s.release(1, p.0, p.1);
    let held = a.take();
    expect!(held.contains("2c")); // "2x", and no click
    expect!(!held.contains("2x"));
    a.s.advance(700);
    a.s.press(1, p.0, p.1);
    b.s.press(2, q.0, q.1);
    b.s.cancel_input(); // b's own goes
    a.s.frames(2);
    a.s.release(1, p.0, p.1);
    b.s.release(2, q.0, q.1);
    let (sa, sb) = (a.take(), b.take());
    expect!(sa.contains("2c") && !sa.contains("2x"));
    expect!(sb.contains("2x") && !sb.contains("2c"));
});

rdil_test_main!();
