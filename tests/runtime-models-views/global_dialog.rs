//! A closed Dialog, and a hidden item, hear a global's change through their Connections
//! (an app's server opens every dialog this way, R19).
//!
//!   .\tests\rdil-test.ps1 -Suites rdil-test-runtime-models-views/global_dialog

use rdil_test::screen::Screen;
use rdil_test::{expect_compare, rdil_test, rdil_test_main};
use rdil_test_runtime_models_views::global_dialog::{DialogBell, GlobalDialogTest};

rdil_test!(GlobalDialog, a_closed_dialog_hears_and_opens, {
    let mut s: Screen<GlobalDialogTest> = Screen::new();
    s.settle(50);
    expect_compare!(s.prop("#droot", "dialogHeard"), "0");
    DialogBell::set_rings(s.cx(), 1);
    s.settle(50);
    expect_compare!(s.prop("#droot", "plainHeard"), "1");
    expect_compare!(s.prop("#droot", "dialogHeard"), "1");
    expect_compare!(s.prop("#droot", "dialogOpen"), "true");
});

rdil_test_main!();
