#!/usr/bin/env python3
"""The ripple probe (tests/controls/screens/ripple-1122b-probe.dil) reads a StateLayer's
`grow` and `fade`, which only the Material family's has: it is compiled for those
styles alone, as spinner-1122d-probe is for Material You, and its test's helpers are
theirs too. Before this, `cargo check -p rdil-test-controls --features simple` (or
cupertino, fluent, all-styles) stopped at the probe. Run once.
"""
import os
import sys

ROOT = os.path.normpath(os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", ".."))
bad = 0
GATE = '#[cfg(any(feature = "material", feature = "materialyou", feature = "material2", feature = "materialp"))]\n'


def sub(rel, old, new):
    global bad
    p = os.path.join(ROOT, rel.replace("/", os.sep))
    raw = open(p, "rb").read()
    crlf = b"\r\n" in raw
    t = raw.decode("utf-8").replace("\r\n", "\n")
    if t.count(old) != 1:
        bad += 1
        print("MISS (%d) %s: %s" % (t.count(old), rel, old.strip().splitlines()[0][:80]))
        return
    t = t.replace(old, new)
    if crlf:
        t = t.replace("\n", "\r\n")
    open(p, "wb").write(t.encode("utf-8"))


sub("tests/controls/build.rs", """        let mut files: Vec<&str> = SCREENS.iter().copied().filter(|s| style == "materialyou" || !s.ends_with("spinner-1122d-probe.dil")).collect();
""", """        // (ripple-1122b-probe reads a StateLayer's `grow` and `fade`: the Material
        // family's has them, materialp's being material2's)
        let rippled = matches!(style, "material" | "materialyou" | "material2" | "materialp");
        let mut files: Vec<&str> = SCREENS.iter().copied().filter(|s| style == "materialyou" || !s.ends_with("spinner-1122d-probe.dil")).filter(|s| rippled || !s.ends_with("ripple-1122b-probe.dil")).collect();
""")
T = "tests/controls/ripple_1122b_test.rs"
sub(T, """use rdil_test::screen::{Screen, ScreenOptions};
use rdil_test::{expect2, expect_near, rdil_test, rdil_test_main};
use rdil_test_controls::style::ripple_1122b_probe::Ripple1122bProbe;
use rdil_ui::generated::NoUp;
use rdil_ui::item::Kind;
use rdil_ui::ItemId;

type P = Ripple1122bProbe;
type S = Screen<P>;
""", """use rdil_test::rdil_test_main;

#[cfg(any(feature = "material", feature = "materialyou", feature = "material2", feature = "materialp"))]
mod family {
    pub use rdil_test::screen::{Screen, ScreenOptions};
    pub use rdil_test::{expect2, expect_near, rdil_test};
    pub use rdil_test_controls::style::ripple_1122b_probe::Ripple1122bProbe;
    pub use rdil_ui::generated::NoUp;
    pub use rdil_ui::item::Kind;
    pub use rdil_ui::ItemId;

    pub type P = Ripple1122bProbe;
    pub type S = Screen<P>;
}
#[cfg(any(feature = "material", feature = "materialyou", feature = "material2", feature = "materialp"))]
use family::*;
""")
sub(T, "/// The square layer's wave: its widest Rectangle", GATE.rstrip("\n") + "\n/// The square layer's wave: its widest Rectangle")
sub(T, "fn press(s: &mut S, on: bool) {", GATE + "fn press(s: &mut S, on: bool) {")
sub(T, "/// The wave's (width, scale, opacity).\n", GATE + "/// The wave's (width, scale, opacity).\n")
sub(T, """#[cfg(any(feature = "material", feature = "materialyou", feature = "material2"))]
rdil_test!(""", GATE + "rdil_test!(")
if bad:
    print("%d miss(es)" % bad)
sys.exit(1 if bad else 0)
