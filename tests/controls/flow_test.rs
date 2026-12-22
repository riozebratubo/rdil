//! A Flow of buttons that has to wrap inside a ScrollView, the gallery's last row (DIL's
//! tests/controls-core/flow_dtest.cpp), against screens/flow-probe.dil.

use rdil_test::screen::{Screen, ScreenOptions};
use rdil_test::{rdil_test, rdil_test_main, verify2};
use rdil_test_controls::style::flow_probe::FlowProbe;

rdil_test!(Flow, wraps_and_stays_covered, {
    rdil_test_controls::install_font();
    let mut s: Screen<FlowProbe> = Screen::with(ScreenOptions { width: 400.0, height: 500.0, scale: 1.0, dt: 0.016, start: 0.0 });
    s.frames(5); // the constructor's own frame is the first of the original's six
    let (row, b1, b3, column) = (s.row(), s.b1(), s.b3(), s.column());
    let t = &s.cx().tree;
    let (flow, b1, b3, col) = (t.frame(row), t.frame(b1), t.frame(b3), t.frame(column));
    verify2!(b3.y > b1.y + 1.0, "the flow wraps its third button onto a second line");
    verify2!(flow.y + flow.h >= b3.y + b3.h - 0.5, "the flow's own height covers every line it wrapped");
    verify2!(col.y + col.h >= flow.y + flow.h - 0.5, "the column covers the flow");
});

rdil_test_main!();
