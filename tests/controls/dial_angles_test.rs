//! Dial's startAngle and endAngle : DIL's tests/controls-pick/dial_angles_probe_dtest.cpp,
//! against screens/dial-angles-probe.dil. The numbers are recorded on
//! the plain Dial, 200 x 200, each drag pressed at the needle (80 px out),
//! moved to the halfway point, then to the target angle and let go; test events land
//! on whole pixels, so the points here are rounded the same way.

use rdil_test::screen::{Screen, ScreenOptions};
use rdil_test::{compare, rdil_test, rdil_test_main, verify};
use rdil_test_controls::style::dial_angles_probe::DialAnglesProbe;

type S = Screen<DialAnglesProbe>;

fn screen() -> S {
    let mut s: S = Screen::with(ScreenOptions { width: 1100.0, height: 220.0, scale: 1.0, ..Default::default() });
    s.frames(2);
    s
}

fn at(ox: f32, deg: f32) -> (f32, f32) {
    let r = f64::from(deg).to_radians();
    ((f64::from(ox) + 100.0 + 80.0 * r.sin() + 0.5).floor() as f32, (100.0 - 80.0 * r.cos() + 0.5).floor() as f32)
}

/// One of the drags: from where the needle is to `deg`.
fn turn(s: &mut S, ox: f32, needle: f64, deg: f32) {
    let (a, b) = (at(ox, needle as f32), at(ox, deg));
    s.press(1, a.0, a.1);
    s.pointer_move(1, ((a.0 + b.0) * 0.5).floor(), ((a.1 + b.1) * 0.5).floor());
    s.pointer_move(1, b.0, b.1);
    s.release(1, b.0, b.1);
    s.frames(1);
}

fn near_to(got: f64, want: f64, what: &str) -> bool {
    let ok = (got - want).abs() < 0.002;
    if !ok {
        println!("  {what}: got {got:.4}, want {want:.4}");
    }
    ok
}

rdil_test!(DialAngles, defaults_are_minus_140_to_140, {
    let mut s = screen();
    compare!(s.a0(), 0.0); // 0.5 is the top
    let to = [0.0, 90.0, 137.0, 150.0, 170.0, -170.0, -150.0, -137.0, -90.0];
    let want = [0.5, 0.8214, 0.9893, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0];
    let mut ok = true;
    for i in 0..9 {
        let needle = s.a0();
        turn(&mut s, 0.0, needle, to[i]);
        ok = near_to(s.v0(), want[i], &format!("to {}", to[i])) && ok;
    }
    verify!(ok);
});

rdil_test!(DialAngles, wrap_goes_to_the_nearer_border, {
    let mut s = screen();
    let to = [120.0, 150.0, 170.0, -170.0, -150.0, -120.0];
    let want = [0.9289, 1.0, 1.0, 0.0, 0.0, 0.0711];
    let mut ok = true;
    for i in 0..6 {
        let needle = s.a1();
        turn(&mut s, 220.0, needle, to[i]);
        ok = near_to(s.v1(), want[i], &format!("to {}", to[i])) && ok;
    }
    verify!(ok);
    compare!(s.wraps(), 1); // 170 -> -170 crossed the gap
});

rdil_test!(DialAngles, other_travels, {
    let mut s = screen();
    let mut ok = true;
    // A whole turn from the top: no gap, and without wrap 359 -> 10 stays at the end.
    for (to, want) in [(90.0, 0.25), (200.0, 0.5550), (300.0, 0.8336), (359.0, 0.9980), (10.0, 1.0)] {
        let needle = s.a2();
        turn(&mut s, 440.0, needle, to);
        ok = near_to(s.v2(), want, "full turn") && ok;
    }
    for (to, want) in [(45.0, 0.75), (100.0, 1.0), (180.0, 1.0), (-100.0, 1.0), (-45.0, 0.25)] {
        let needle = s.a3();
        turn(&mut s, 660.0, needle, to);
        ok = near_to(s.v3(), want, "half turn") && ok;
    }
    // DIL's old travel, set by hand.
    for (to, want) in [(0.0, 0.5), (130.0, 0.9811), (140.0, 1.0)] {
        let needle = s.a4();
        turn(&mut s, 880.0, needle, to);
        ok = near_to(s.v4(), want, "-135..135") && ok;
    }
    verify!(ok);
});

rdil_test_main!();
