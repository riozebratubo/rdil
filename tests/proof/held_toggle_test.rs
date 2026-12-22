//! A handler inside what a component holds reads that component's property and writes it
//! back, twice (R10: full screen went on and not off).
//!
//!   .\tests\rdil-test.ps1 -Suites rdil-test-proof/held_toggle

use rdil_test::screen::Screen;
use rdil_test::{compare, rdil_test, rdil_test_main};
use rdil_test_proof::held_toggle::HeldToggle;

rdil_test!(HeldToggle, reads_what_it_wrote, {
    let mut s: Screen<HeldToggle> = Screen::new();
    s.settle(2000);
    let mode = |s: &mut Screen<HeldToggle>| s.prop("#win", "mode");
    for want in [5, 2, 5, 2] {
        s.tap_at(50.0, 20.0);
        s.settle(500);
        compare!(mode(&mut s), want.to_string());
    }
    for want in [5, 2, 5, 2] {
        s.tap_at(50.0, 60.0);
        s.settle(500);
        compare!(mode(&mut s), want.to_string());
    }
    compare!(s.prop("#win", "heard"), "8");
    for want in [true, false] {
        s.tap_at(50.0, 100.0);
        s.settle(500);
        compare!(s.prop("#win", "flag"), want.to_string());
    }
});

rdil_test_main!();
