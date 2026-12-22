//! Controls review 30 (2026-11-22) fixes: DIL's
//! tests/regress/controls-1122d/controls_1122d_dtest.cpp against
//! screens/controls-1122d-probe.dil.

use rdil_test::screen::{Screen, ScreenOptions};
use rdil_test::{compare_near, rdil_test, rdil_test_main, verify};
use rdil_test_controls::style::controls_1122d_probe::Controls1122dProbe;
use rdil_ui::generated::NoUp;
use rdil_ui::ItemId;

type P = Controls1122dProbe;
type S = Screen<P>;

fn screen() -> S {
    Screen::with(ScreenOptions { width: 600.0, height: 600.0, scale: 1.0, ..Default::default() })
}

/// Two fingers about (200, 200), `from` and then `to` dp either side of it.
fn spread(s: &mut S, from: f32, to: f32, press_first: bool, steps: i32) {
    if press_first {
        s.press(1, 200.0 - from, 200.0);
        s.press(2, 200.0 + from, 200.0);
    }
    for i in 1..=steps {
        let d = from + (to - from) * i as f32 / steps as f32;
        s.pointer_move(1, 200.0 - d, 200.0);
        s.pointer_move(2, 200.0 + d, 200.0);
    }
}

fn lift(s: &mut S, at: f32) {
    s.release(1, 200.0 - at, 200.0);
    s.release(2, 200.0 + at, 200.0);
    s.frames(2);
}

// ---- 7. PinchHandler: points that meet --------------------------------------
rdil_test!(R30Pinch, points_that_meet_do_not_freeze_the_pinch, {
    let mut s = screen();
    s.frames(2);
    spread(&mut s, 10.0, 0.0, true, 5);
    verify!(s.pinching());
    spread(&mut s, 0.0, 20.0, false, 10);
    compare_near!(s.zoom(), 2.0, 0.05);
    lift(&mut s, 20.0);
    verify!(!s.pinching());
});

// ---- 5. CodeView: the widest row follows the font ---------------------------
rdil_test!(R30CodeView, the_rows_narrow_when_the_font_shrinks, {
    let mut s = screen();
    s.frames(4);
    let (wide, cw) = (s.cv_row_width(), s.cv_char_width());
    verify!(wide > 300.0);
    s.call_with(|k, cx, c| k.fn_dil_p_set_font(cx, c, &mut NoUp, 10.0));
    s.frames(4);
    let cw2 = s.cv_char_width();
    let want = f64::from(s.cv_longest()) * cw2 + cw2 * 2.0;
    println!("  row {wide:.1} (char {cw:.2}) -> {:.1} (char {cw2:.2}), longest {}, want {want:.1}", s.cv_row_width(), s.cv_longest());
    verify!(cw2 < cw * 0.75);
    verify!(s.cv_row_width() < wide * 0.75);
    compare_near!(s.cv_row_width(), want, cw2 * 1.5);
});

// ---- 6. TimePicker: a small dial ---------------------------------------------
rdil_test!(R30TimePicker, a_small_dial_keeps_its_inner_ring_inside, {
    let mut s = screen();
    s.frames(2);
    verify!(s.tp_inner() > 0.0);
    verify!(s.tp_inner() < s.tp_outer());
    compare_near!(s.tp_outer(), 60.0 - 30.0 * 120.0 / 256.0, 0.01);
    compare_near!(s.tp_inner(), 60.0 - 76.0 * 120.0 / 256.0, 0.01);
    s.call_with(|k, cx, c| k.fn_dil_p_set_dial(cx, c, &mut NoUp, 256.0));
    s.frames(2);
    compare_near!(s.tp_outer(), 98.0, 0.01);
    compare_near!(s.tp_inner(), 52.0, 0.01);
});

// ---- 4. Positioner transitions: targetIndexes shared -------------------------
// Each row slides in from 100 dp right of its place over targetIndexes.length * 2 =
// 400 ms: about halfway at 200 ms, home by 500, every row the same.
rdil_test!(R30Transitions, every_run_sees_the_passes_targets, {
    let mut s = screen();
    s.frame();
    let Some(col) = s.find("#pop").item() else {
        verify!(false);
        return;
    };
    s.advance(200);
    let rel = |s: &mut S, r: ItemId| {
        let t = &s.cx().tree;
        t.frame(r).x - t.frame(col).x
    };
    let rows: Vec<ItemId> = s.cx().tree.get(col).map(|n| n.kids().to_vec()).unwrap_or_default();
    verify!(rows.len() == 200);
    if rows.len() != 200 {
        return;
    }
    let (first, last) = (rel(&mut s, rows[0]), rel(&mut s, rows[199]));
    println!("  out at 200 ms: first {first:.2}, last {last:.2}");
    verify!(first > 30.0 && first < 70.0);
    compare_near!(last, first, 0.5);
    s.advance(300);
    for &r in &rows {
        compare_near!(rel(&mut s, r), 0.0, 0.01);
    }
});

rdil_test_main!();
