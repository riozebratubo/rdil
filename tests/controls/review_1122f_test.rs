//! Controls review 32 (2026-11-22) fixes: DIL's
//! tests/regress/controls-1122f/controls_1122f_dtest.cpp against
//! screens/controls-1122f-probe.dil.

use std::time::Instant;

use rdil_test::screen::{Screen, ScreenOptions};
use rdil_test::{compare, rdil_test, rdil_test_main, verify};
use rdil_test_controls::style::controls_1122f_probe::Controls1122fProbe;
use rdil_ui::generated::NoUp;
use rdil_ui::{toast, Ctx, Cx};

type P = Controls1122fProbe;
type S = Screen<P>;

fn screen() -> S {
    Screen::with(ScreenOptions { width: 1200.0, height: 900.0, scale: 1.0, ..Default::default() })
}

fn call(s: &mut S, f: fn(&mut P, &mut Cx, &Ctx, &mut NoUp)) {
    s.call_with(|k, cx, c| f(k, cx, c, &mut NoUp));
}

fn high_at(s: &mut S, x: f64, y: f64) -> i32 {
    let mut n = -2;
    s.call_with(|k, cx, c| n = k.fn_high_note_at(cx, c, &mut NoUp, x, y));
    n
}

fn odd_at(s: &mut S, x: f64, y: f64) -> i32 {
    let mut n = -2;
    s.call_with(|k, cx, c| n = k.fn_odd_note_at(cx, c, &mut NoUp, x, y));
    n
}

// ---- 1. PianoKeyboard: the white key answers beside an undrawn black key -----
rdil_test!(R32Piano, white_key_under_a_missing_black_key, {
    let mut s = screen();
    s.frames(2);
    // G9 is 80..100 dp; G#9 (128) would sit on its right edge.
    for (x, want) in [(90.0, 127), (98.0, 127), (99.5, 127), (100.0, -1), (80.0, 126)] {
        compare!(high_at(&mut s, x, 30.0), want);
    }
});

// ---- 2. PianoKeyboard: black keys on whole dp, noteAt as drawn ----------------
rdil_test!(R32Piano, black_keys_on_whole_dp_and_hit_as_drawn, {
    let mut s = screen();
    s.frames(2);
    // 333 / 14 = 23.79 a key; the C/D line at 24, half a black key 7: C# is 17..32.
    compare!(s.odd_half() as f32, 7.0);
    let mut wx1 = -1.0;
    s.call_with(|k, cx, c| wx1 = k.fn_odd_white_x(cx, c, &mut NoUp, 1) as f32);
    compare!(wx1, 24.0);
    for (x, y, want) in [(16.5, 10.0, 60), (17.0, 10.0, 61), (31.5, 10.0, 61), (32.0, 10.0, 62), (47.6, 90.0, 62), (71.2, 90.0, 65)] {
        compare!(odd_at(&mut s, x, y), want);
    }
});

// ---- 3. Check groups: 3000 members, checked all at once ------------------------
rdil_test!(R32Group, a_big_group_checks_all_with_one_state_change, {
    let t0 = Instant::now();
    let mut s = screen();
    s.frames(2);
    println!("  built 3000 + first frames: {:.1} ms", t0.elapsed().as_secs_f64() * 1000.0);
    compare!(s.big_state(), 0);
    call(&mut s, |k, cx, c, up| k.fn_reset_big_changes(cx, c, up));
    let t0 = Instant::now();
    call(&mut s, |k, cx, c, up| k.fn_big_check_all(cx, c, up));
    let check_ms = t0.elapsed().as_secs_f64() * 1000.0;
    s.frames(2);
    println!("  checkAll of 3000: {check_ms:.2} ms, checkState changes {}", s.big_state_changes());
    compare!(s.big_state(), 2);
    // Once, 0 to 2: not through 1 (partly checked) member by member.
    compare!(s.big_state_changes(), 1);
    call(&mut s, |k, cx, c, up| k.fn_reset_big_changes(cx, c, up));
    call(&mut s, |k, cx, c, up| k.fn_big_uncheck_all(cx, c, up));
    s.frames(2);
    compare!(s.big_state(), 0);
    compare!(s.big_state_changes(), 1);
});

rdil_test!(R32Group, exclusive_group_still_keeps_one_and_shows_it, {
    let mut s = screen();
    s.frames(2);
    verify!(s.ex1_on());
    call(&mut s, |k, cx, c, up| k.fn_ex_pick3(cx, c, up));
    s.frames(2);
    verify!(!s.ex1_on());
    verify!(!s.ex2_on());
    verify!(s.ex3_on());
    verify!(s.ex_shows3());
});

rdil_test!(R32Group, auto_exclusive_siblings_only_touch_their_own_row, {
    let mut s = screen();
    s.frames(2);
    verify!(s.a1_on());
    verify!(s.b1_on());
    call(&mut s, |k, cx, c, up| k.fn_pick_a2(cx, c, up));
    s.frames(2);
    verify!(!s.a1_on());
    verify!(s.a2_on());
    verify!(s.b1_on()); // another parent: left alone
    verify!(!s.b2_on());
});

// ---- 4. Toast: shown, held and gone ---------------------------------------------
rdil_test!(R32Toast, a_toast_comes_and_goes, {
    let mut s = screen();
    s.frames(2);
    toast::show(s.cx(), "Saved to a folder with a long enough name to wrap onto a second line, maybe", toast::SHORT);
    s.frames(30);
    verify!(toast::pending(s.cx()));
    s.frames(200); // 2 s + the fade, at 60 frames a second
    verify!(!toast::pending(s.cx()));
});

rdil_test_main!();
