//! Controls review PASS 9 (2026-10-07), geometry: DIL's tests/regress/controls-1007d/
//! controls_1007d_dtest.cpp against screens/controls-1007d-probe.dil. Each check states
//! the expected behaviour. The ripple and border cases look at pictures (`--features grab`).

use rdil_test::screen::{Screen, ScreenOptions};
use rdil_test::{expect2, rdil_test, rdil_test_main};
use rdil_test_controls::style::controls_1007d_probe::ControlsProbe1007d;

type S = Screen<ControlsProbe1007d>;

fn screen() -> S {
    let mut s: S = Screen::with(ScreenOptions { width: 420.0, height: 900.0, scale: 1.0, ..Default::default() });
    expect2!(s.settle(2000), "the screen settles");
    s
}

// a Button's label with less room than it wants is elided inside the padding.
rdil_test!(ControlsPass9, narrow_button_label_inside_the_padding, {
    let mut s = screen();
    let (b, t) = (s.rect("#bn"), s.rect("text:'A very long caption indeed'"));
    let lo = b.x + s.bn_left_pad() as f32;
    let hi = b.x + b.w - s.bn_right_pad() as f32;
    expect2!(t.x >= lo - 2.0, format!("the label starts at the left padding: label x {}, padding edge {lo}", t.x));
    expect2!(t.x + t.w <= hi + 2.0, format!("the label ends inside the right padding: label end {}, padding edge {hi}", t.x + t.w));
});

// a Button wider than its label centres the label.
rdil_test!(ControlsPass9, wide_button_label_centred, {
    let mut s = screen();
    let (b, t) = (s.rect("#bw"), s.rect("text:'Save'"));
    let (bc, tc) = (b.x + b.w * 0.5, t.x + t.w * 0.5);
    expect2!((bc - tc).abs() <= 1.5, format!("the label sits in the middle: button centre {bc}, label centre {tc}"));
});

// A TabButton outside a bar hugs its label, and its width holds frame after frame.
rdil_test!(ControlsPass9, standalone_tab_button_width_holds, {
    let mut s = screen();
    let w1 = s.tba_w() as f32;
    expect2!(w1 > 60.0, format!("a standalone tab is about its label's width; got {w1}"));
    s.frames(30);
    let w2 = s.tba_w() as f32;
    expect2!((w1 - w2).abs() <= 0.5, format!("the width holds over 30 frames: {w1} then {w2}"));
    expect2!(s.settle(2000), "the screen settles again");
    let w3 = s.tba_w() as f32;
    expect2!((w1 - w3).abs() <= 0.5, format!("the width holds across another settle: {w1} then {w3}"));
});

// a CheckBox's label sits at the leading edge, clear of the indicator.
rdil_test!(ControlsPass9, wide_check_box_label_at_the_leading_edge, {
    let mut s = screen();
    let (b, t) = (s.rect("#cbw"), s.rect("text:'Wrap long lines'"));
    let want = b.x + (s.cbw_left_pad() + s.cbw_ind() + s.cbw_gap()) as f32;
    expect2!((t.x - want).abs() <= 2.0, format!("the label starts beside the indicator: label x {}, wanted {want}", t.x));
});

// a Switch's label the same.
rdil_test!(ControlsPass9, wide_switch_label_at_the_leading_edge, {
    let mut s = screen();
    let (b, t) = (s.rect("#sww"), s.rect("text:'Mobile data'"));
    let want = b.x + (s.sww_left_pad() + s.sww_ind() + s.sww_gap()) as f32;
    expect2!((t.x - want).abs() <= 2.0, format!("the label starts beside the indicator: label x {}, wanted {want}", t.x));
});

#[cfg(feature = "grab")]
mod pictures {
    use super::*;
    use rdil_test::grab::Bitmap;

    fn px(b: &Bitmap, x: i32, y: i32) -> &[u8] {
        let i = ((y * b.w + x) * 4) as usize;
        &b.rgba[i..i + 3]
    }

    fn rgb(b: &Bitmap, x: i32, y: i32) -> String {
        let p = px(b, x, y);
        format!("{},{},{}", p[0], p[1], p[2])
    }

    fn diff(p: &[u8], q: &[u8]) -> i32 {
        (0..3).map(|i| (i32::from(p[i]) - i32::from(q[i])).abs()).max().unwrap_or(0)
    }

    // The ripple stays inside the control's rounded silhouette.
    rdil_test!(ControlsPass9, ripple_stays_inside_the_rounded_corner, {
        let mut s = screen();
        let b = s.rect("#rip");
        let r = s.rip_radius() as f32;
        // A style whose buttons are square-ish has no curve to poke past.
        if r < 8.0 {
            return;
        }
        let before = s.grab();
        expect2!(before.ok(), "the screen grabs");
        let (px_, py) = (b.x + 0.2 * r, b.y + b.h - 0.2 * r);
        s.press(0, px_, py);
        s.frames(3);
        let during = s.grab();
        expect2!(during.ok(), "the pressed screen grabs");
        s.release(0, px_, py);
        s.frames(40);
        // Outside the silhouette but inside the box: nothing changes. Inside it: the ripple.
        let (ox, oy) = ((b.x + 0.2 * r) as i32, (b.y + b.h - 0.2 * r) as i32 - 1);
        let (ix, iy) = ((b.x + 0.5 * r) as i32, (b.y + b.h - 0.5 * r) as i32);
        expect2!(diff(px(&before, ox, oy), px(&during, ox, oy)) <= 2, format!("the corner outside the curve stays the page's ({} before, {} pressed)", rgb(&before, ox, oy), rgb(&during, ox, oy)));
        expect2!(diff(px(&before, ix, iy), px(&during, ix, iy)) >= 3, format!("the ripple shows inside the curve ({} before, {} pressed)", rgb(&before, ix, iy), rgb(&during, ix, iy)));
    });

    // it draws a Rectangle's border entirely inside the item.
    rdil_test!(ControlsPass9, thick_border_stays_inside_the_frame, {
        let mut s = screen();
        let b = s.rect("#bord");
        let shot = s.grab();
        expect2!(shot.ok(), "the screen grabs");
        let y = (b.y + b.h * 0.5) as i32;
        let page = (b.x - 10.0) as i32;
        let (l, rr) = (b.x as i32 - 2, b.x as i32 + 2);
        expect2!(diff(px(&shot, l, y), px(&shot, page, y)) <= 2, format!("two px left of the frame is the page ({} vs {})", rgb(&shot, l, y), rgb(&shot, page, y)));
        expect2!(diff(px(&shot, rr, y), px(&shot, page, y)) >= 3, format!("two px right of the frame is the stroke ({} vs {})", rgb(&shot, rr, y), rgb(&shot, page, y)));
    });
}

rdil_test_main!();
