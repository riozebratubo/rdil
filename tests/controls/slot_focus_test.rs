//! D88: a component's `slot delegate` (docs/dil_controls/12-your-own-controls.md's Chips),
//! filled by the screen with Buttons, inside a `for` block in a Flow: Tab reaches the first
//! chip and Space clicks it, and a tap picks one (doc parity: DIL picked it, rdil never
//! ran the slot's `clicked pick` for an instance's delegate).
//!
//!   .\tests\rdil-test.ps1 -Suites rdil-test-controls/slot_focus_test

#[path = "support.rs"]
mod support;

use rdil_test::{rdil_test, rdil_test_main, verify2};
use rdil_test_controls::style::slot_focus_probe::SlotFocusProbe;
use support::*;

rdil_test!(SlotFocusProbe, tab_then_space_picks_the_first_chip, {
    let mut s = screen::<SlotFocusProbe>(800.0);
    s.frames(4);
    let root = s.root();
    s.key(0x0100_0001, 0, ""); // Tab
    s.frames(2);
    let f = s.cx().tree.active_focus_item(root);
    verify2!(f.is_some(), "Tab gives something the focus");
    s.key(0x20, 0, " "); // Space
    s.frames(4);
    verify2!(s.prop("#moodChips", "picked") == "0", "Space on it picks the first chip");
});

rdil_test!(SlotFocusProbe, a_tap_picks_a_chip, {
    let mut s = screen::<SlotFocusProbe>(800.0);
    s.frames(4);
    let root = s.root();
    s.key(0x0100_0001, 0, ""); // Tab: the first chip, to find it
    s.frames(2);
    let f = s.cx().tree.active_focus_item(root);
    tap_item(&mut s, f, 0.5, 0.5);
    s.frames(4);
    verify2!(s.prop("#moodChips", "picked") == "0", "a tap on the first chip picks it");
});

rdil_test_main!();
