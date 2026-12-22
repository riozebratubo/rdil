//! A Connections on a global inside a block's copies (DIL's blocks_dtest.cpp GlobalInCopies,
//! dilc review 2026-10-22; rdilc emitted none of it until 2026-12-13): every copy hears the
//! change once and runs its handler as itself -- each chip sees its own slot -- and a copy
//! made after a change does not hear it.
//!
//!   .\tests\rdil-test.ps1 -Suites rdil-test-runtime-models-views/blocks_global

use rdil_test::screen::{Screen, ScreenOptions};
use rdil_test::{expect_compare, rdil_test, rdil_test_main};
use rdil_test_runtime_models_views::blocks_global::BlocksGlobalTest;
use rdil_test_runtime_models_views::blocks_global::BlocksStation;
use rdil_ui::reflect::Value;

rdil_test!(GlobalInCopies, every_copy_hears_the_change_as_itself, {
    let mut s: Screen<BlocksGlobalTest> = Screen::with_setup(ScreenOptions::default(), |cx| BlocksStation::set_channel(cx, 0));
    s.settle(50);
    // nothing changed yet: the copies' first look is no change
    expect_compare!(s.prop("#groot", "heardChips"), "0");
    expect_compare!(s.prop("#groot", "heardTimers"), "0");
    expect_compare!(s.prop("#groot", "heardRows"), "0");

    BlocksStation::set_channel(s.cx(), 2);
    s.settle(50);
    expect_compare!(s.prop("#groot", "heardChips"), "3");
    expect_compare!(s.prop("#groot", "heardTimers"), "3");
    expect_compare!(s.prop("#groot", "heardRows"), "3");
    // only one chip lit, as its own handler decided
    expect_compare!(s.prop("#groot", "litChips"), "1");
    expect_compare!(s.prop("#groot", "lastLit"), "chip 2");

    // no change, no second call
    s.frames(5);
    expect_compare!(s.prop("#groot", "heardChips"), "3");
});

rdil_test!(GlobalInCopies, a_copy_made_later_hears_only_later_changes, {
    // set before the screen is made, as DIL's case does
    let mut s: Screen<BlocksGlobalTest> = Screen::with_setup(ScreenOptions::default(), |cx| BlocksStation::set_channel(cx, 1));
    s.settle(50);
    s.set_prop("#groot", "count", Value::Int(5));
    s.settle(50);
    // two new chips, no change for any
    expect_compare!(s.prop("#groot", "heardChips"), "0");

    BlocksStation::set_channel(s.cx(), 5);
    s.settle(50);
    // all 5 chips heard the next change
    expect_compare!(s.prop("#groot", "heardChips"), "5");
    expect_compare!(s.prop("#groot", "lastLit"), "chip 5");
});

rdil_test_main!();
