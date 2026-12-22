//! Controls review PASS 14 (2026-10-08), geometry and UX: DIL's
//! tests/regress/controls-1008b/controls_1008b_dtest.cpp against
//! screens/controls-1008b-probe.dil. The style-parity checks are gated on the material2
//! style's metrics, as DIL's; the picture checks need `--features grab`.

use rdil_test::screen::{Screen, ScreenOptions};
use rdil_test::{expect2, expect_compare, rdil_test, rdil_test_main};
use rdil_test_controls::style::controls_1008b_probe::ControlsProbe1008b;
use rdil_test_controls::style::theme::Theme as T;
use rdil_ui::generated::NoUp;
use rdil_ui::Cx;

type S = Screen<ControlsProbe1008b>;

fn screen() -> S {
    let mut s: S = Screen::with(ScreenOptions { width: 420.0, height: 900.0, scale: 1.0, ..Default::default() });
    expect2!(s.settle(2000), "the screen settles");
    s
}

/// Whether this build's Theme is material2's (the only style that insets a Button 6 dp).
fn is_material2(cx: &Cx) -> bool {
    (T::button_inset(cx) as f32 - 6.0).abs() < 0.01
}

// AbstractButton with autoRepeat: the release at the end clicks once more.
rdil_test!(ControlsPass14, autorepeat_release_clicks_once_more, {
    let mut s = screen();
    let r = s.rect("#ar");
    let (cx, cy) = (r.x + r.w * 0.5, r.y + r.h * 0.5);
    s.press(1, cx, cy);
    s.advance(400);
    let k = s.ar_clicks();
    expect2!(k >= 2, format!("the repeats ran while held: {k}"));
    s.release(1, cx, cy);
    s.frames(3);
    expect_compare!(s.ar_clicks(), k + 1);
});

// Material ToolButton: padding 6 on a 48 x 48 background at least.
rdil_test!(ControlsPass14, material2_tool_button_is_a_touch_target, {
    let mut s = screen();
    if !is_material2(s.cx()) {
        return; // not the material2 style: skipped
    }
    let (tb, tl) = (s.rect("#tb"), s.rect("#tbl"));
    expect2!((tb.h - 48.0).abs() <= 1.0, format!("the ToolButton is {} tall; material2 ToolButton is 48 (its Ripple background)", tb.h));
    expect2!((tb.w - 48.0f32.max(tl.w + 12.0)).abs() <= 2.0, format!("the ToolButton is {} wide round a {} label; it pads 6 a side on a background 48 wide at least", tb.w, tl.w));
});

// Material ToolButton draws its state as a disc when no wider than tall.
rdil_test!(ControlsPass14, material2_square_tool_button_state_is_a_disc, {
    let mut s = screen();
    if !is_material2(s.cx()) {
        return;
    }
    let h = s.rect("#tbh");
    expect2!((h.w - 48.0).abs() <= 1.0 && (h.h - 48.0).abs() <= 1.0, format!("the hamburger button is {} x {}; expected 48 x 48", h.w, h.h));
    let disc = h.h * (1.0 - 2.0 * 0.1464);
    expect2!((s.tbh_radius() as f32 - disc * 0.5).abs() <= 0.5, format!("the hamburger button's corner radius is {}; a disc of {disc} wants {}", s.tbh_radius(), disc * 0.5));
    expect2!((s.tbh_inset() as f32 - (h.w - disc) * 0.5).abs() <= 0.5, format!("the hamburger button's background is inset {}; the disc sits {} in", s.tbh_inset(), (h.w - disc) * 0.5));
    let w = s.rect("#tbw");
    expect2!(w.w > w.h + 1.0, format!("the long-label button is wider than tall: {} x {}", w.w, w.h));
    expect2!(s.tbw_radius() as f32 <= 0.5 && s.tbw_inset() as f32 <= 0.5, format!("the long-label button's state is the whole square box (radius {}, inset {})", s.tbw_radius(), s.tbw_inset()));
});

// A ToolTip shows ABOVE the item it belongs to.
rdil_test!(ControlsPass14, tool_tip_shows_above_its_item, {
    let mut s = screen();
    s.call_with(|k, cx, c| k.fn_show_tip(cx, c, &mut NoUp));
    s.frames(8);
    expect2!(s.tip_up(), "the tip is up");
    let (tip, btn) = (s.rect("#tip"), s.rect("#tt"));
    expect2!(tip.h > 0.0 && tip.w > 0.0, "the tip has a frame");
    expect2!(tip.y + tip.h <= btn.y + 0.5, format!("the tip's bottom is at {}, the button's top at {}: it shows the tip above", tip.y + tip.h, btn.y));
    if is_material2(s.cx()) {
        expect2!(tip.h >= 31.5, format!("the tip is {} tall; material2 tooltipHeight is 32", tip.h));
    }
});

// Material GroupBox indents its title by 12.
rdil_test!(ControlsPass14, material2_group_box_title_is_indented, {
    let mut s = screen();
    if !is_material2(s.cx()) {
        return;
    }
    let (gb, t) = (s.rect("#gb"), s.rect("text:'Net'"));
    expect2!(((t.x - gb.x) - 12.0).abs() <= 1.0, format!("the title starts {} dp in; material2 GroupBox indents 12", t.x - gb.x));
});

// Material MenuBarItem is 40 tall.
rdil_test!(ControlsPass14, material2_menu_bar_item_is_forty_tall, {
    let mut s = screen();
    if !is_material2(s.cx()) {
        return;
    }
    let it = s.rect("#mbi");
    expect2!(it.h <= 44.0, format!("the bar item is {} tall; material2 MenuBarItem is 40", it.h));
});

// A Dialog with no buttons is its content plus the paddings tall.
rdil_test!(ControlsPass14, buttonless_dialog_has_no_footer_room, {
    let mut s = screen();
    s.call_with(|k, cx, c| k.fn_dlg_open(cx, c, &mut NoUp));
    expect2!(s.settle(2000), "the open settles");
    expect2!(s.dlg_up(), "the dialog is up");
    let card = s.rect("#dlg");
    let (top, bottom) = (T::dialog_top_padding(s.cx()) as f32, T::dialog_padding(s.cx()) as f32);
    let want = top + 40.0 + bottom;
    expect2!(card.h > 0.0, "the dialog has a frame");
    expect2!((card.h - want).abs() <= 1.5, format!("the card is {} tall; the content and its paddings are {want} (top {top}, bottom {bottom})", card.h));
});

#[cfg(feature = "grab")]
mod pictures {
    use super::*;
    use rdil_test::grab::Bitmap;

    fn px(b: &Bitmap, x: i32, y: i32) -> [u8; 3] {
        let i = ((y * b.w + x) * 4) as usize;
        [b.rgba[i], b.rgba[i + 1], b.rgba[i + 2]]
    }

    fn diff3(a: [u8; 3], b: [u8; 3]) -> i32 {
        (0..3).map(|i| (i32::from(a[i]) - i32::from(b[i])).abs()).max().unwrap_or(0)
    }

    fn rgb(b: &Bitmap, x: i32, y: i32) -> String {
        let p = px(b, x, y);
        format!("{},{},{}", p[0], p[1], p[2])
    }

    /// The first and last pixel along a line that differ from `refc` by more than `tol`.
    fn span(b: &Bitmap, pts: impl Iterator<Item = (i32, i32)>, refc: [u8; 3], tol: i32) -> (i32, i32) {
        let (mut first, mut last) = (-1, -1);
        for (i, (x, y)) in pts.enumerate() {
            if diff3(px(b, x, y), refc) > tol {
                if first < 0 {
                    first = i as i32;
                }
                last = i as i32;
            }
        }
        (first, last)
    }

    fn width((f, l): (i32, i32)) -> i32 {
        if f < 0 { 0 } else { l - f + 1 }
    }

    fn row_map(b: &Bitmap, y: i32, x0: i32, x1: i32, refc: [u8; 3], tol: i32) -> String {
        (x0.max(0)..x1.min(b.w)).map(|x| if diff3(px(b, x, y), refc) > tol { '#' } else { '.' }).collect()
    }

    // A RadioButton's ring: its outer edge is the indicator box.
    rdil_test!(ControlsPass14, radio_ring_is_the_indicator_size, {
        let mut s = screen();
        let r = s.rect("#rb");
        let (ind, pad) = (T::indicator_size(s.cx()) as f32, T::indicator_padding(s.cx()) as f32);
        let shot = s.grab();
        expect2!(shot.ok(), "the screen grabs");
        let (cy, x0) = ((r.y + r.h * 0.5) as i32, r.x as i32);
        let bg = px(&shot, x0 + 1, cy);
        let x1 = (r.x + pad + ind + 6.0) as i32;
        let sp = span(&shot, (x0.max(0)..x1.min(shot.w)).map(|x| (x, cy)), bg, 24);
        expect2!(sp.0 >= 0, format!("a ring is drawn on the centre row; row: {}", row_map(&shot, cy, x0, x0 + 60, bg, 24)));
        expect2!(width(sp) as f32 >= ind - 0.5, format!("the ring spans {} px across; indicatorSize is {ind} (pad {pad})", width(sp)));
        let cx = (r.x + pad + ind * 0.5) as i32;
        let bgv = px(&shot, cx, r.y as i32 + 1);
        let sv = span(&shot, ((r.y as i32).max(0)..((r.y + r.h) as i32).min(shot.h)).map(|y| (cx, y)), bgv, 24);
        expect2!(width(sv) as f32 >= ind - 0.5, format!("the ring spans {} px down; indicatorSize is {ind}", width(sv)));
    });

    // Material CheckBox: padding 8, so the box's left edge is 8 dp in.
    rdil_test!(ControlsPass14, material2_check_box_box_sits_at_padding_eight, {
        let mut s = screen();
        if !is_material2(s.cx()) {
            return;
        }
        let r = s.rect("#cb");
        let shot = s.grab();
        expect2!(shot.ok(), "the screen grabs");
        let (cy, x0) = ((r.y + r.h * 0.5) as i32, r.x as i32);
        let bg = px(&shot, x0 + 1, cy);
        let sp = span(&shot, (x0..x0 + 40).map(|x| (x, cy)), bg, 24);
        expect2!(sp.0 >= 0, format!("a box is drawn on the centre row: {}", row_map(&shot, cy, x0, x0 + 60, bg, 24)));
        expect2!((sp.0 as f32 - 8.0).abs() <= 1.0, format!("the box starts {} dp in; material2 CheckBox pads 8", sp.0));
    });

    // An M3 switch (52 x 32): the thumb is 16 dp off and 24 dp on.
    rdil_test!(ControlsPass14, m3_switch_thumb_is_16_off_and_24_on, {
        let mut s = screen();
        if (T::switch_width(s.cx()) as f32 - 52.0).abs() > 0.01 || (T::switch_height(s.cx()) as f32 - 32.0).abs() > 0.01 {
            return; // not an M3 52 x 32 switch: skipped
        }
        let shot = s.grab();
        expect2!(shot.ok(), "the screen grabs");
        let spad = T::switch_pad(s.cx()) as f32;
        for (id, want, which) in [("#sw", 16.0f32, "off"), ("#sw2", 24.0, "on")] {
            let r = s.rect(id);
            let (ix, cy) = ((r.x + spad) as i32, (r.y + r.h * 0.5) as i32);
            let track = px(&shot, ix + 4, cy); // past the 2 dp outline
            let sp = span(&shot, (ix + 3..ix + 52 - 3).map(|x| (x, cy)), track, 40);
            expect2!((width(sp) as f32 - want).abs() <= 1.5, format!("the {which} thumb is {} px across (from {}); M3 and material2 draw {want} (track {}; row: {})", width(sp), sp.0 + 3, rgb(&shot, ix + 4, cy), row_map(&shot, cy, ix, ix + 52, track, 40)));
        }
    });

    // Material Slider pads 6: the handle at value 0 begins 6 dp in.
    rdil_test!(ControlsPass14, material2_slider_is_padded_six, {
        let mut s = screen();
        if !is_material2(s.cx()) {
            return;
        }
        let r = s.rect("#sl");
        let shot = s.grab();
        expect2!(shot.ok(), "the screen grabs");
        let c = T::handle_color(s.cx()).v;
        let handle = [(c & 0xff) as u8, ((c >> 8) & 0xff) as u8, ((c >> 16) & 0xff) as u8];
        let cy = (r.y + r.h * 0.5) as i32;
        let first = (r.x as i32..(r.x + 40.0) as i32).find(|&x| diff3(px(&shot, x, cy), handle) <= 24);
        expect2!(first.is_some(), "the handle is drawn on the centre row");
        let f = first.unwrap_or(0);
        expect2!((f - r.x as i32) as f32 >= 5.0, format!("the handle starts {} dp in; material2 Slider pads 6", f - r.x as i32));
    });

    // A ripple grows to the control's own silhouette: on a square-cornered tab it fills
    // the corners.
    rdil_test!(ControlsPass14, tab_ripple_grows_into_its_square_corners, {
        let mut s = screen();
        if T::pressed_opacity(s.cx()) <= 0.0 {
            return; // no press layer in this style: skipped
        }
        let b = s.rect("#tab");
        let before = s.grab();
        expect2!(before.ok(), "the screen grabs");
        s.press(0, b.x + b.w * 0.5, b.y + b.h * 0.5);
        s.frames(30); // ~480 ms: the 280 ms grow is over
        let during = s.grab();
        expect2!(during.ok(), "the pressed screen grabs");
        s.release(0, b.x + b.w * 0.5, b.y + b.h * 0.5);
        s.frames(40);
        let (l, r, t, m) = (b.x as i32 + 1, (b.x + b.w) as i32 - 2, b.y as i32 + 1, (b.y + b.h) as i32 - 2);
        let (cx, cy) = ((b.x + b.w * 0.5) as i32, (b.y + b.h * 0.5) as i32);
        let mid = diff3(px(&before, cx, cy), px(&during, cx, cy));
        expect2!(mid >= 3, format!("the middle is tinted under the finger ({mid})"));
        for (i, (x, y)) in [(l, t), (r, t), (l, m), (r, m)].into_iter().enumerate() {
            let d = diff3(px(&before, x, y), px(&during, x, y));
            expect2!(d >= 3, format!("corner {i} of the tab is tinted like the middle (changed by {d} where the middle changed by {mid})"));
        }
    });
}

rdil_test_main!();
