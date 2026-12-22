//! The outlined TextField's label gap and a ComboBox's hover look (2026-12-20): DIL's
//! tests/controls-core/outline_gap_probe_dtest.cpp against screens/outline-gap-probe.dil.
//! - A field taken round focus -> Tab away -> focus again draws as it did the first time
//!   each way. Before the emitters' fix (a pass running its still-dirty earlier passes
//!   first) Tabbing out left an 8 px gap in the top edge, and focusing again drew the label
//!   across the edge: TextField writes its box's gapWidth in its own pass 1.
//! - A ComboBox under a resting mouse looks hovered (material2's tint, hoverTint).
//! The outlined box with a label gap is material2's and materialp's:
//!
//!     cargo test -p rdil-test-controls --no-default-features --features materialp,grab --test outline_gap_test
//!     cargo test -p rdil-test-controls --no-default-features --features material2,grab --test outline_gap_test

#![cfg_attr(not(all(feature = "grab", any(feature = "material2", feature = "materialp"))), allow(unused))]

use rdil_test::screen::{Screen, ScreenOptions};
use rdil_test::{expect2, expect_compare, rdil_test, rdil_test_main};
use rdil_test_controls::style::outline_gap_probe::OutlineGap;

type S = Screen<OutlineGap>;

#[cfg(all(feature = "grab", any(feature = "material2", feature = "materialp")))]
mod pics {
    use super::*;
    use rdil_test::grab::Bitmap;

    pub fn screen() -> S {
        rdil_test_controls::mob_font();
        Screen::with(ScreenOptions { width: 400.0, height: 240.0, scale: 1.0, ..Default::default() })
    }

    /// The field's top edge and the room its floating label rides up into: 12 px above the
    /// field to 4 px into it, which the (blinking) caret stays out of.
    pub fn shot(s: &mut S) -> Bitmap {
        s.advance(1000);
        let r = s.rect("#f1");
        s.grab().crop(r.x, r.y - 12.0, r.w, 16.0)
    }

    pub fn differing(a: &Bitmap, b: &Bitmap) -> i64 {
        if a.w != b.w || a.h != b.h || a.rgba.is_empty() {
            return -1;
        }
        a.rgba.chunks(4).zip(b.rgba.chunks(4)).filter(|(p, q)| p != q).count() as i64
    }
}

#[cfg(all(feature = "grab", any(feature = "material2", feature = "materialp")))]
rdil_test!(OutlineGap, focus_round_trip_draws_as_before, {
    let mut s = pics::screen();
    let idle1 = pics::shot(&mut s);
    s.tap("#f1");
    let focus1 = pics::shot(&mut s);
    expect2!(pics::differing(&idle1, &focus1) > 0, "focusing the field changes its top edge");
    s.key(rdil_ui::keys::Key_Tab, 0, "");
    let idle2 = pics::shot(&mut s);
    s.tap("#f1");
    let focus2 = pics::shot(&mut s);
    let d1 = pics::differing(&idle1, &idle2);
    expect2!(d1 == 0, &format!("tabbed away: {d1} px differ from the field before it was focused"));
    let d2 = pics::differing(&focus1, &focus2);
    expect2!(d2 == 0, &format!("focused again: {d2} px differ from the first focus"));
});

#[cfg(all(feature = "grab", any(feature = "material2", feature = "materialp")))]
rdil_test!(OutlineGap, combo_shows_hover, {
    let mut s = pics::screen();
    s.hover(390.0, 230.0);
    s.advance(500);
    let r = s.rect("#combo");
    let away = s.grab().crop(r.x, r.y, r.w, r.h);
    s.hover(r.x + r.w * 0.5, r.y + r.h * 0.5);
    s.advance(500);
    expect_compare!(s.prop("#combo", "hovered"), "true".to_string());
    let over = s.grab().crop(r.x, r.y, r.w, r.h);
    let d = pics::differing(&away, &over);
    expect2!(d > 0, &format!("hovered: {d} px differ from the combo with the pointer away"));
});

rdil_test_main!();
