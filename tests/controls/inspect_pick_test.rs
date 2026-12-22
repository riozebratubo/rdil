//! The live inspector's Pick (D88, rdil_ui::inspect; DIL's dil_inspect press filter), on
//! screens/basic-test.dil: while picking, a press selects the deepest shown item under it
//! and the app never hears it; the next press reaches the app as usual.
//!
//!   .\tests\rdil-test.ps1 -Suites rdil-test-controls/inspect_pick_test

#[path = "support.rs"]
mod support;

use rdil_test::{rdil_test, rdil_test_main, verify2};
use rdil_test_controls::style::basic_test::BasicTest;
use support::*;

rdil_test!(BasicTest, pick_takes_the_press, {
    let mut s = screen::<BasicTest>(2000.0);
    s.frames(4);
    rdil_ui::inspect::install_without_server(s.cx());

    let b = item(&mut s, "#box");
    rdil_ui::inspect::set_picking(true);
    tap_item(&mut s, b, 0.5, 0.5);
    let (picked, still) = rdil_ui::inspect::highlighted();
    verify2!(!still, "the press ended the pick");
    verify2!(!flag(&mut s, "#box", "checked"), "the CheckBox did not hear the press");
    // the deepest shown item under the press: the CheckBox or something drawn in it
    let inside = picked.is_some_and(|p| {
        let mut at = Some(p);
        while let Some(it) = at {
            if Some(it) == b {
                return true;
            }
            at = s.cx().tree.get(it).and_then(|n| n.parent);
        }
        false
    });
    verify2!(inside, "what was picked is the CheckBox or inside it");

    tap_item(&mut s, b, 0.5, 0.5);
    verify2!(flag(&mut s, "#box", "checked"), "the next tap reaches the app: it checks");
    let (after, _) = rdil_ui::inspect::highlighted();
    verify2!(after == picked, "and the pick's outline stays where it was");
});

rdil_test_main!();
