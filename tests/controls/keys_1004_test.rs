//! Keys.forwardTo, Keys.priority, Keys.onShortcutOverride, Shortcut chords and
//! Shortcut.context (2026-10-04): DIL's tests/regress/keys-1004/keys_1004_dtest.cpp against
//! screens/keys-1004.dil.

use rdil_test::screen::{Screen, ScreenOptions};
use rdil_test::{expect2, expect_compare, rdil_test, rdil_test_main};
use rdil_test_controls::style::keys_1004::Keys1004;
use rdil_ui::generated::NoUp;
use rdil_ui::keys::*;
use rdil_ui::{Ctx, Cx};

type P = Keys1004;
type S = Screen<P>;

fn screen() -> S {
    let mut s: S = Screen::with(ScreenOptions { width: 400.0, height: 300.0, scale: 1.0, ..Default::default() });
    expect2!(s.settle(2000), "the screen settles");
    s
}

fn call(s: &mut S, f: fn(&mut P, &mut Cx, &Ctx, &mut NoUp)) {
    s.call_with(|k, cx, c| f(k, cx, c, &mut NoUp));
}

fn ch(c: char) -> i32 {
    c as i32
}

// An item's keys go to the items forwardTo names first, in order, while nobody accepts
// them (the order); what holds the holder hears only what none of them took.
rdil_test!(Keys1004, forward_to_in_order_until_accepted, {
    let mut s = screen();
    s.key(ch('A'), 0, ""); // fa takes it: holder's own handler never hears it
    expect_compare!(s.holder_n(), 0);
    expect_compare!(s.a_n(), 1);
    expect_compare!(s.b_n(), 0);
    expect_compare!(s.outer_n(), 0);
    s.key(ch('B'), 0, ""); // fa declines, fb takes it
    expect_compare!(s.holder_n(), 0);
    expect_compare!(s.a_n(), 2);
    expect_compare!(s.b_n(), 1);
    expect_compare!(s.outer_n(), 0);
    s.key(ch('C'), 0, ""); // nobody takes it: holder hears it, then what holds holder
    expect_compare!(s.holder_n(), 1);
    expect_compare!(s.a_n(), 3);
    expect_compare!(s.b_n(), 2);
    expect_compare!(s.outer_n(), 1);
});

// BeforeItem: Keys hears the key first and the field still types it. AfterItem: the field
// types it and, having taken it, Keys never hears it.
rdil_test!(Keys1004, priority_before_and_after_the_items_own_handling, {
    let mut s = screen();
    call(&mut s, |k, cx, c, up| k.fn_focus_before(cx, c, up));
    s.advance(50); // a focused field's cursor blinks: it never settles
    s.key(ch('X'), 0, "x");
    expect_compare!(s.before_n(), 1);
    expect_compare!(s.before_text(), "x");
    call(&mut s, |k, cx, c, up| k.fn_focus_after(cx, c, up));
    s.advance(50);
    s.key(ch('Y'), 0, "y");
    expect_compare!(s.after_n(), 0);
    expect_compare!(s.after_text(), "y");
    // A key the field leaves alone does reach an AfterItem Keys.
    s.key(Key_F5, 0, "");
    expect_compare!(s.after_n(), 1);
});

// onShortcutOverride keeps a key from the Shortcuts and lets it through as a press.
rdil_test!(Keys1004, shortcut_override_claims_a_key, {
    let mut s = screen();
    s.key(ch('K'), ControlModifier, "");
    expect_compare!(s.short_k(), 0);
    expect_compare!(s.k_n(), 1);
    s.key(ch('J'), ControlModifier, "");
    expect_compare!(s.single_n(), 1);
});

// Chords fire on the last press; either half alone does nothing.
rdil_test!(Keys1004, chords_fire_on_the_last_press, {
    let mut s = screen();
    s.key(ch('M'), ControlModifier, "");
    expect_compare!(s.chord_n(), 0);
    expect_compare!(s.chord2_n(), 0);
    s.key(ch('C'), ControlModifier, "");
    expect_compare!(s.chord_n(), 1);
    expect_compare!(s.chord2_n(), 0);
    s.key(ch('M'), ControlModifier, "");
    s.key(ch('U'), ControlModifier, "");
    expect_compare!(s.chord_n(), 1);
    expect_compare!(s.chord2_n(), 1);
    // Ctrl+C alone is no part of it.
    s.key(ch('C'), ControlModifier, "");
    expect_compare!(s.chord_n(), 1);
    // Four presses; and the other sequence of the same Shortcut.
    s.key(ch('Q'), ControlModifier, "");
    s.key(ch('A'), 0, "");
    s.key(ch('B'), 0, "");
    expect_compare!(s.chord3_n(), 0);
    s.key(ch('C'), 0, "");
    expect_compare!(s.chord3_n(), 1);
    s.key(Key_F7, 0, "");
    expect_compare!(s.chord3_n(), 2);
});

// A sequence given up on: too long a wait, a press that does not carry it on, Escape.
rdil_test!(Keys1004, chords_give_up, {
    let mut s = screen();
    s.key(ch('M'), ControlModifier, "");
    s.advance(2000);
    s.key(ch('C'), ControlModifier, "");
    expect_compare!(s.chord_n(), 0); // 1.5 s is the limit
    s.key(ch('M'), ControlModifier, "");
    s.key(ch('X'), 0, "x"); // not the next press
    expect2!(s.holder_n() > 0, "it reached the item as a key");
    s.key(ch('C'), ControlModifier, "");
    expect_compare!(s.chord_n(), 0);
    s.key(ch('M'), ControlModifier, "");
    s.key(Key_Escape, 0, "");
    expect_compare!(s.esc_n(), 0); // Escape ended the sequence and went no further
    s.key(Key_Escape, 0, "");
    expect_compare!(s.esc_n(), 1);
    // A modifier on its way to the next press is not a press.
    s.key(ch('M'), ControlModifier, "");
    s.key(Key_Control, 0, "");
    s.key(ch('C'), ControlModifier, "");
    expect_compare!(s.chord_n(), 1);
});

rdil_test!(Keys1004, application_context_shortcut_fires, {
    let mut s = screen();
    s.key(ch('L'), ControlModifier, "");
    expect_compare!(s.app_n(), 1);
});

rdil_test_main!();
