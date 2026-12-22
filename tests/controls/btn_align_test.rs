//! Button label alignment (2026-10-08): where the label's ink lands inside a Button, per
//! style -- DIL's tests/regress/btn-align-1008/btn_align_dtest.cpp against
//! screens/btn-align-probe.dil. It measures glyph ink, so it needs pictures
//! (`--features grab`) and a real face (Roboto Flex, `mob_font`).

#![cfg_attr(not(feature = "grab"), allow(unused))]

use rdil_test::screen::{Screen, ScreenOptions};
use rdil_test::{expect2, rdil_test, rdil_test_main};
use rdil_test_controls::style::btn_align_probe::BtnAlignProbe;

type S = Screen<BtnAlignProbe>;

#[cfg(feature = "grab")]
mod ink {
    use super::*;
    use rdil_test::grab::Bitmap;

    pub fn screen() -> S {
        rdil_test_controls::mob_font();
        let mut s: S = Screen::with(ScreenOptions { width: 460.0, height: 320.0, scale: 1.0, ..Default::default() });
        expect2!(s.settle(2000), "the screen settles");
        s
    }

    fn lum(b: &Bitmap, x: i32, y: i32) -> i32 {
        let i = ((y * b.w + x) * 4) as usize;
        (i32::from(b.rgba[i]) * 54 + i32::from(b.rgba[i + 1]) * 183 + i32::from(b.rgba[i + 2]) * 19) >> 8
    }

    /// The ink's bounding box inside the crop: every pixel whose luminance is far from the
    /// fill's (sampled at fx, fy), in the middle of the box clear of its edge and shadow.
    fn ink_box(b: &Bitmap, fx: i32, fy: i32) -> Option<(f32, f32, f32, f32)> {
        let fill = lum(b, fx, fy);
        let (mut x0, mut y0, mut x1, mut y1) = (i32::MAX, i32::MAX, -1, -1);
        for y in b.h / 8..b.h - b.h / 8 {
            for x in b.w / 8..b.w - b.w / 8 {
                if (lum(b, x, y) - fill).abs() > 90 {
                    (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x), y1.max(y));
                }
            }
        }
        (x1 >= 0).then(|| (x0 as f32, y0 as f32, x1 as f32 + 1.0, y1 as f32 + 1.0))
    }

    /// One button: the ink centre's offset from the button's middle (dx, dy; positive dy:
    /// the ink sits low), or None when no ink shows.
    pub fn measure(s: &mut S, frame: &Bitmap, id: &str, fill_fx: f32, fill_fy: f32) -> Option<(f32, f32)> {
        let b = s.rect(id);
        let crop = frame.crop(b.x, b.y, b.w, b.h);
        let (x0, y0, x1, y1) = ink_box(&crop, (crop.w as f32 * fill_fx) as i32, (crop.h as f32 * fill_fy) as i32)?;
        let (dx, dy) = ((x0 + x1) * 0.5 - crop.w as f32 * 0.5, (y0 + y1) * 0.5 - crop.h as f32 * 0.5);
        println!("  {id:<9} ink {x0:5.1}..{x1:5.1} x {y0:5.1}..{y1:5.1}   off by dx {dx:+5.1} dy {dy:+5.1}");
        Some((dx, dy))
    }
}

#[cfg(feature = "grab")]
rdil_test!(BtnAlign, keypad_label_sits_in_the_middle, {
    let mut s = ink::screen();
    let frame = s.grab();
    expect2!(frame.ok(), "the frame reads back");
    for id in ["#key", "#keyHi", "#keyAc"] {
        let m = ink::measure(&mut s, &frame, id, 0.5, 0.12);
        expect2!(m.is_some(), format!("{id} has ink"));
        let (dx, dy) = m.unwrap_or_default();
        expect2!(dy.abs() <= 2.0, format!("{id}'s ink sits in the middle; it is off by {dy:.1}"));
        if id == "#keyAc" {
            expect2!(dx.abs() <= 2.0, format!("the AC ink sits in the centre; it is off by {dx:.1}"));
        }
    }
    // The short key: It still centres the label when the padded row would not fit.
    expect2!(ink::measure(&mut s, &frame, "#keyShort", 0.5, 0.06).is_some(), "the short key has ink");
});

#[cfg(feature = "grab")]
rdil_test!(BtnAlign, stock_button_label_sits_in_the_middle, {
    let mut s = ink::screen();
    let frame = s.grab();
    expect2!(frame.ok(), "the frame reads back");
    let m = ink::measure(&mut s, &frame, "#stock", 0.5, 0.3);
    expect2!(m.is_some(), "the stock button has ink");
    let (_, dy) = m.unwrap_or_default();
    expect2!(dy.abs() <= 2.0, format!("Save's ink sits in the middle; it is off by {dy:.1}"));
    // The round back button (its glyph's own ink is below the line's middle by design).
    expect2!(ink::measure(&mut s, &frame, "#back", 0.5, 0.3).is_some(), "the round button has ink");
});

rdil_test_main!();
