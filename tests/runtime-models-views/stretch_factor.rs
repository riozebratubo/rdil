//! stretch-factor-probe.dil: DIL's tests/runtime-layout/stretch_factor_probe_dtest.cpp, the
//! same sizes.

use rdil_test::screen::{Screen, ScreenOptions};
use rdil_test::{expect2, rdil_test, rdil_test_main};
use rdil_test_runtime_models_views::stretch_factor_probe::StretchFactorProbe;

/// (element, its height rather than its width, size)
const WANT: &[(&str, bool, f32)] = &[
    ("#la0h_0", false, 131.67),
    ("#la0h_1", false, 263.33),
    ("#la1h_0", false, 331.67),
    ("#la1h_1", false, 663.33),
    ("#lb0h_0", false, 197.5),
    ("#lb0h_1", false, 197.5),
    ("#lb1h_0", false, 497.5),
    ("#lb1h_1", false, 497.5),
    ("#lc0h_0", false, 98.75),
    ("#lc0h_1", false, 296.25),
    ("#lc1h_0", false, 248.75),
    ("#lc1h_1", false, 746.25),
    ("#ld0h_0", false, 340.0),
    ("#ld0h_1", false, 10.0),
    ("#ld0h_2", false, 40.0),
    ("#ld1h_0", false, 940.0),
    ("#ld1h_1", false, 10.0),
    ("#ld1h_2", false, 40.0),
    ("#le0h_0", false, 60.0),
    ("#le0h_1", false, 335.0),
    ("#le1h_0", false, 60.0),
    ("#le1h_1", false, 935.0),
    ("#lf0h_0", false, 63.0),
    ("#lf0h_1", false, 292.0),
    ("#lf0h_2", false, 25.0),
    ("#lf1h_0", false, 183.0),
    ("#lf1h_1", false, 772.0),
    ("#lf1h_2", false, 25.0),
    ("#lg0h_0", false, 190.0),
    ("#lg0h_1", false, 190.0),
    ("#lg0h_2", false, 10.0),
    ("#lg1h_0", false, 490.0),
    ("#lg1h_1", false, 490.0),
    ("#lg1h_2", false, 10.0),
    ("#lh0h_0", false, 329.17),
    ("#lh0h_1", false, 65.83),
    ("#lh1h_0", false, 829.17),
    ("#lh1h_1", false, 165.83),
    ("#la0v_0", true, 131.67),
    ("#la0v_1", true, 263.33),
    ("#la1v_0", true, 331.67),
    ("#la1v_1", true, 663.33),
    ("#lb0v_0", true, 197.5),
    ("#lb0v_1", true, 197.5),
    ("#lb1v_0", true, 497.5),
    ("#lb1v_1", true, 497.5),
    ("#lc0v_0", true, 98.75),
    ("#lc0v_1", true, 296.25),
    ("#lc1v_0", true, 248.75),
    ("#lc1v_1", true, 746.25),
    ("#ld0v_0", true, 340.0),
    ("#ld0v_1", true, 10.0),
    ("#ld0v_2", true, 40.0),
    ("#ld1v_0", true, 940.0),
    ("#ld1v_1", true, 10.0),
    ("#ld1v_2", true, 40.0),
    ("#le0v_0", true, 60.0),
    ("#le0v_1", true, 335.0),
    ("#le1v_0", true, 60.0),
    ("#le1v_1", true, 935.0),
    ("#lf0v_0", true, 63.0),
    ("#lf0v_1", true, 292.0),
    ("#lf0v_2", true, 25.0),
    ("#lf1v_0", true, 183.0),
    ("#lf1v_1", true, 772.0),
    ("#lf1v_2", true, 25.0),
    ("#lg0v_0", true, 190.0),
    ("#lg0v_1", true, 190.0),
    ("#lg0v_2", true, 10.0),
    ("#lg1v_0", true, 490.0),
    ("#lg1v_1", true, 490.0),
    ("#lg1v_2", true, 10.0),
    ("#lh0v_0", true, 329.17),
    ("#lh0v_1", true, 65.83),
    ("#lh1v_0", true, 829.17),
    ("#lh1v_1", true, 165.83),
    ("#gc0_0", false, 216.0),
    ("#gc0_1", false, 144.0),
    ("#gc0_3", false, 216.0),
    ("#gc1_0", false, 576.0),
    ("#gc1_1", false, 384.0),
    ("#gc1_3", false, 576.0),
    ("#gr0_0", true, 83.33),
    ("#gr0_1", true, 166.67),
    ("#gr1_0", true, 250.0),
    ("#gr1_1", true, 500.0),
];

rdil_test!(StretchFactor, shares_room_by_the_factors, {
    let mut s: Screen<StretchFactorProbe> = Screen::with(ScreenOptions { width: 1100.0, height: 900.0, scale: 1.0, ..Default::default() });
    s.frames(3);
    let mut bad = String::new();
    for &(id, vertical, size) in WANT {
        let r = s.rect(id);
        let got = if vertical { r.h } else { r.w };
        if (got - size).abs() > 0.5 {
            bad.push_str(&format!("{id}: got {got}, want {size}; "));
        }
    }
    expect2!(bad.is_empty(), &bad);
});

rdil_test_main!();
