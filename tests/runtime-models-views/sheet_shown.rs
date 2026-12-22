//! A sheet in an overlay that starts hidden (samples/calculator's settings, 2026-12-13): once
//! the overlay is shown, the sheet's width, height and y all follow the overlay's size. The
//! height stayed 0 before: one geometry watch for all three readers, noted by whichever ran
//! first (rdilc geo.rs, dilc geo_seen_marks).
//!
//!   .\tests\rdil-test.ps1 -Suites rdil-test-runtime-models-views/sheet_shown

use rdil_test::screen::Screen;
use rdil_test::{expect_compare, rdil_test, rdil_test_main};
use rdil_test_runtime_models_views::sheet_shown::{SheetShownNow, SheetShownSpring};
use rdil_ui::reflect::Value;

rdil_test!(SheetShown, every_reader_follows_the_shown_overlay, {
    let mut s: Screen<SheetShownNow> = Screen::new();
    s.settle(20);
    s.set_prop("#nroot", "pos", Value::Real(1.0));
    s.settle(20);
    expect_compare!(s.prop("#nroot", "sheetW"), "360");
    expect_compare!(s.prop("#nroot", "sheetH"), "176");   // 2 x 60 + 56; was 0
    let h = s.prop("#nroot", "rootH");
    expect_compare!(s.prop("#nroot", "sheetBottom"), h);   // y was the bottom
});

rdil_test!(SheetShown, a_sheet_sliding_in_on_a_spring, {
    let mut s: Screen<SheetShownSpring> = Screen::new();
    s.settle(20);
    s.set_prop("#sroot", "pos", Value::Real(1.0));
    s.settle(400);
    expect_compare!(s.prop("#sroot", "sheetH"), "176");
    let h = s.prop("#sroot", "rootH");
    expect_compare!(s.prop("#sroot", "sheetBottom"), h);
});

rdil_test_main!();
