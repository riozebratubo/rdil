//! Controls review 30 (2026-11-22) #1, Material You only: the wavy BusySpinner's sweep
//! eased per half, so it rests at both ends -- DIL's
//! tests/regress/controls-1122d/spinner_1122d_dtest.cpp against
//! screens/spinner-1122d-probe.dil.

use rdil_test::screen::Screen;
use rdil_test::{compare_near, rdil_test, rdil_test_main, verify};
use rdil_test_controls::style::spinner_1122d_probe::Spinner1122dProbe;
use rdil_ui::generated::NoUp;

type S = Screen<Spinner1122dProbe>;

fn sweep_at(s: &mut S, g: f64) -> f64 {
    s.call_with(|k, cx, c| k.fn_dil_p_set_grow(cx, c, &mut NoUp, g));
    s.frames(1);
    s.sweep()
}

rdil_test!(R30Spinner, the_sweep_rests_at_both_ends, {
    let mut s: S = Screen::new();
    s.frames(1);
    compare_near!(sweep_at(&mut s, 0.0), 10.0, 0.01);
    compare_near!(sweep_at(&mut s, 0.5), 290.0, 0.01);
    compare_near!(sweep_at(&mut s, 1.0), 10.0, 0.01);
    let near_full = sweep_at(&mut s, 0.5) - sweep_at(&mut s, 0.49);
    let near_sliver = sweep_at(&mut s, 0.01) - sweep_at(&mut s, 0.0);
    let middle = sweep_at(&mut s, 0.26) - sweep_at(&mut s, 0.25);
    println!("  change over 1%: at full {near_full:.3}, at sliver {near_sliver:.3}, between {middle:.3}");
    verify!(near_full < 0.5);
    verify!(near_sliver < 0.5);
    verify!(middle > 10.0);
    // ...and the way back down mirrors the way up.
    let (down, up) = (sweep_at(&mut s, 0.75), sweep_at(&mut s, 0.25));
    compare_near!(down, up, 0.01);
});

rdil_test_main!();
