//! ColorPicker (the ColorDialog's body, inline) and ColorPickerPalette (a colour picked from
//! swatches: the app's, or the "simple", "good", "lightgood" and "pastelgood" presets),
//! 2026-11-18: DIL's tests/controls-pick/color_picker_probe_dtest.cpp, against
//! screens/color-picker-probe.dil.

use rdil_test::screen::{Screen, ScreenOptions};
use rdil_test::{compare, rdil_test, rdil_test_main, verify};
use rdil_test_controls::style::color_picker::ColorPicker;
use rdil_test_controls::style::color_picker_probe::ColorPickerProbe;
use rdil_test_controls::style::color_dialog::ColorDialog;
use rdil_ui::generated::NoUp;
use rdil_ui::keys::*;
use rdil_ui::popup::any_open;
use rdil_ui::{Color, Ctx, Cx, ItemId, Rect};

type P = ColorPickerProbe;

#[path = "support.rs"]
mod support;
use support::control;
type S = Screen<P>;

fn screen() -> S {
    let mut s: S = Screen::with(ScreenOptions { width: 900.0, height: 700.0, scale: 1.0, ..Default::default() });
    s.frames(2);
    s
}

fn call(s: &mut S, f: fn(&mut P, &mut Cx, &Ctx, &mut NoUp)) {
    s.call_with(|k, cx, c| f(k, cx, c, &mut NoUp));
}

fn rgb(r: u8, g: u8, b: u8) -> u32 {
    Color::rgba(r, g, b, 255).v
}

/// Each channel within one step: the HSL round trip rounds.
fn near_rgb(got: Color, r: i32, g: i32, b: i32) -> bool {
    let v = got.v;
    let (gr, gg, gb) = ((v & 0xff) as i32, ((v >> 8) & 0xff) as i32, ((v >> 16) & 0xff) as i32);
    let ok = (gr - r).abs() <= 1 && (gg - g).abs() <= 1 && (gb - b).abs() <= 1;
    if !ok {
        println!("  got {gr},{gg},{gb} want {r},{g},{b}");
    }
    ok
}

/// The middle of a swatch of a palette at (ox, oy), `per` a row, 32 big, 8 apart (4 dp in
/// from the palette's edge: +16 still lands inside, 4..36).
fn tap_swatch(s: &mut S, ox: f32, oy: f32, per: i32, i: i32) {
    s.tap_at(ox + (i % per) as f32 * 40.0 + 16.0, oy + (i / per) as f32 * 40.0 + 16.0);
    s.frames(1);
}

fn key(s: &mut S, code: i32) {
    s.key(code, 0, "");
}

/// The first item at or under `it` whose component is a ColorPicker: its frame and its
/// square's height.
fn picker_under(cx: &mut Cx, it: Option<ItemId>) -> Option<(Rect, f64)> {
    let it = it?;
    if let Some(comp) = cx.tree.component_of(it)
        && let Some(Some(h)) = comp.with(cx, |k, _| k.as_any_mut().downcast_mut::<ColorPicker>().map(|p| p.square_height()))
    {
        return Some((cx.tree.frame(it), h));
    }
    let kids: Vec<ItemId> = (0..).map_while(|i| cx.tree.child_at(it, i)).collect();
    kids.into_iter().find_map(|k| picker_under(cx, Some(k)))
}

rdil_test!(ColorPicker, takes_the_colour_written_from_outside, {
    let mut s = screen();
    compare!(s.picked().v, rgb(255, 0, 0));
    verify!(s.p_hue() < 0.001 || s.p_hue() > 0.999);
    verify!(s.p_sat() > 0.999);
    verify!(s.p_light() > 0.499 && s.p_light() < 0.501);
    compare!(s.picker_edits(), 0);
    verify!(s.picker_h() > 200.0); // the square and the strips under it
});

rdil_test!(ColorPicker, a_tap_on_the_square_picks_and_says_edited, {
    let mut s = screen();
    s.tap_at(150.0, 112.0); // half way across, half way down (the square 12 in): s 0.5, l 0.5
    s.frames(1);
    verify!(near_rgb(s.picked(), 191, 64, 64));
    compare!(s.picker_edits(), 1);
    // Written from outside again: taken, and not an edit.
    call(&mut s, |k, cx, c, up| k.fn_dil_p_set_outside(cx, c, up));
    s.frames(1);
    compare!(s.picked().v, rgb(0, 255, 0));
    compare!(s.picker_edits(), 1);
});

rdil_test!(ColorDialog, built_on_the_picker_its_pick_reaches_a_binding, {
    let mut s = screen();
    compare!(s.dlg_sel().v, rgb(0, 0, 255));
    call(&mut s, |k, cx, c, up| k.fn_open_dlg(cx, c, up));
    s.settle(2000);
    verify!(s.dlg_open());
    // The dialog's square is the top of its ColorPicker (an overlay the selectors do not
    // walk): its middle is s 0.5, l 0.5, the hue of blue.
    // (DIL's `s->dlg().picker()`: the ColorDialog's own `picker`, its ColorPicker's item)
    let picker = control(&mut s, "#dlg", |d: &mut ColorDialog, _, _| Some(d.picker()));
    let found = picker_under(s.cx(), picker);
    verify!(found.is_some());
    let Some((r, square)) = found else { return };
    verify!(r.w > 100.0);
    s.tap_at(r.x + r.w * 0.5, r.y + 12.0 + square as f32 * 0.5); // the square is 12 dp in
    s.frames(1);
    verify!(near_rgb(s.dlg_sel(), 64, 64, 191));
    call(&mut s, |k, cx, c, up| k.fn_accept_dlg(cx, c, up));
    s.settle(2000);
    verify!(s.dlg_accepted());
    verify!(near_rgb(s.dlg_sel(), 64, 64, 191));
});

rdil_test!(ColorPickerPalette, presets_and_sizes, {
    let s = screen();
    compare!(s.good_count(), 20);
    compare!(s.good_w(), 5.0 * 40.0 - 8.0 + 8.0); // + 4 dp a side for the rings
    compare!(s.good_h(), 4.0 * 40.0 - 8.0 + 8.0);
    compare!(s.simple_count(), 12);
    compare!(s.simple_w(), 12.0 * 40.0 - 8.0 + 8.0); // unsized: one row
    compare!(s.simple_h(), 40.0);
    compare!(s.odd_count(), 20); // unknown preset: "good"
    compare!(s.odd_w(), 20.0 * 24.0 - 4.0 + 8.0);
    compare!(s.light_count(), 20);
    compare!(s.pastel_count(), 20);
    compare!(s.pastel_first().v, rgb(0xFF, 0xD6, 0xD2));
});

rdil_test!(ColorPickerPalette, own_colours_wrap_at_the_width, {
    let mut s = screen();
    compare!(s.own_per_row(), 5); // (200 + 8) / 40
    compare!(s.own_h(), 80.0); // two rows, + 4 dp a side
    compare!(s.own_index(), 2); // #2e7d32
    compare!(s.own_name(), "#C62828");
    tap_swatch(&mut s, 400.0, 220.0, 5, 6); // second row, #ffeb3b
    compare!(s.own_index(), 6);
});

rdil_test!(ColorPickerPalette, a_tap_picks_once, {
    let mut s = screen();
    compare!(s.good_index(), -1);
    tap_swatch(&mut s, 400.0, 20.0, 5, 10); // Blue
    compare!(s.good_sel().v, rgb(0x35, 0x6D, 0xDC));
    compare!(s.good_index(), 10);
    compare!(s.good_edits(), 1);
    tap_swatch(&mut s, 400.0, 20.0, 5, 10); // the same again: nothing new
    compare!(s.good_edits(), 1);
    tap_swatch(&mut s, 400.0, 20.0, 5, 0);
    compare!(s.good_index(), 0);
    compare!(s.good_edits(), 2);
    call(&mut s, |k, cx, c, up| k.fn_write_good(cx, c, up)); // from outside: no edit
    s.frames(1);
    compare!(s.good_index(), 10);
    compare!(s.good_edits(), 2);
    s.tap_at(400.0 + 40.0, 20.0 + 40.0); // the gap between swatches (4 dp in: 36..44)
    s.frames(1);
    compare!(s.good_index(), 10);
    // ...but a press just beside a swatch (2 dp off it, short of the gap's middle) is
    // that swatch's.
    s.tap_at(400.0 + 38.0, 20.0 + 20.0);
    s.frames(1);
    compare!(s.good_index(), 0);
});

rdil_test!(ColorPickerPalette, arrow_keys_pick_like_a_radio_group, {
    let mut s = screen();
    call(&mut s, |k, cx, c, up| k.fn_focus_good(cx, c, up));
    s.frames(1);
    key(&mut s, Key_Right); // from the first (none picked) to the second
    compare!(s.good_index(), 1);
    key(&mut s, Key_Down);
    compare!(s.good_index(), 6);
    key(&mut s, Key_Left);
    compare!(s.good_index(), 5);
    compare!(s.good_edits(), 3);
    key(&mut s, Key_Up);
    key(&mut s, Key_Up); // past the top: not taken, nothing moves
    compare!(s.good_index(), 0);
    compare!(s.good_edits(), 4);
});

rdil_test!(ColorPickerPalette, custom_swatch, {
    let mut s = screen();
    compare!(s.cust_cells(), 13);
    compare!(s.cust_h(), 4.0 * 40.0 - 8.0 + 8.0);
    compare!(s.cust_index(), -1); // #123456 is none of them
    verify!(!any_open(s.cx()));
    tap_swatch(&mut s, 400.0, 420.0, 4, 12); // the "+": opens the dialog, picks nothing
    compare!(s.cust_index(), -1);
    s.frames(2);
    // The dialog, made only for a palette with the swatch, opens when asked.
    verify!(any_open(s.cx()));
    key(&mut s, Key_Escape); // (DIL: popup_close_top())
    s.frames(2);
    call(&mut s, |k, cx, c, up| k.fn_cust_accept(cx, c, up)); // as the dialog's OK leaves it
    s.frames(1);
    compare!(s.cust_index(), 12);
});

// allowCustom switched on in the handler that calls openCustom(): the dialog, made after
// the request, opens all the same (review 2026-11-20c).
rdil_test!(ColorPickerPalette, custom_dialog_opens_when_allowed_in_the_same_handler, {
    let mut s = screen();
    verify!(!any_open(s.cx()));
    call(&mut s, |k, cx, c, up| k.fn_late_open(cx, c, up));
    s.frames(4);
    verify!(any_open(s.cx()));
    key(&mut s, Key_Escape);
    s.frames(2);
});

rdil_test!(ColorPickerPalette, leading_and_trailing_colours_around_a_preset, {
    let s = screen();
    compare!(s.lead_count(), 15); // 2 + simple's 12 + 1
    compare!(s.lead_cells(), 16); // and the "+"
    compare!(s.lead_first().v, Color::rgba(0, 0, 0, 0).v);
    compare!(s.lead_last().v, rgb(0x12, 0x34, 0x56));
    compare!(s.lead_name0(), "Transparent");
    compare!(s.lead_name1(), "White");
    compare!(s.lead_name2(), "White"); // simple's own first
    compare!(s.lead_name14(), "#123456");
});

rdil_test!(ColorPickerPalette, transparent_is_a_colour_and_has_selection_ticks_none, {
    let mut s = screen();
    // selectedColor is transparent, a shown swatch, but hasSelection is false.
    verify!(!s.lead_has());
    compare!(s.lead_index(), -1);
    verify!(!s.lead_custom()); // a transparent customColor is no custom one
    tap_swatch(&mut s, 650.0, 20.0, 5, 1); // White
    compare!(s.lead_index(), 1);
    verify!(s.lead_has());
    compare!(s.lead_edits(), 1);
    tap_swatch(&mut s, 650.0, 20.0, 5, 0); // Transparent: picked like any colour
    compare!(s.lead_index(), 0);
    compare!(s.lead_sel().v, Color::rgba(0, 0, 0, 0).v);
    compare!(s.lead_edits(), 2);
    tap_swatch(&mut s, 650.0, 20.0, 5, 0); // again: nothing new
    compare!(s.lead_edits(), 2);
    call(&mut s, |k, cx, c, up| k.fn_lead_transparent_custom(cx, c, up)); // said to hold one
    s.frames(1);
    verify!(s.lead_custom());
});

/// The menu's swatch i: the menu opens under the button (650, 300, 32 tall) by 4, with 12
/// of padding; 5 a row, 32 big, 8 apart.
fn tap_menu_swatch(s: &mut S, i: i32) {
    s.tap_at(650.0 + 12.0 + (i % 5) as f32 * 40.0 + 16.0, 344.0 + 12.0 + (i / 5) as f32 * 40.0 + 16.0);
    s.settle(2000);
}

rdil_test!(ColorPickerPalette, menu_is_the_default_a_tap_picks_and_closes, {
    let mut s = screen();
    compare!(s.menu_h(), 40.0); // the style's buttons' height (material: 40); it was a fixed 32
    compare!(s.menu_per_row(), 5);
    verify!(!s.menu_open());
    compare!(s.menu_index(), -1);
    s.tap_at(670.0, 316.0); // the button
    s.settle(2000);
    verify!(s.menu_open());
    tap_menu_swatch(&mut s, 3); // Red
    verify!(!s.menu_open());
    compare!(s.menu_sel().v, rgb(255, 0, 0));
    compare!(s.menu_index(), 3);
    compare!(s.menu_edits(), 1);
    // Open again and press outside: closed, nothing picked.
    s.tap_at(670.0, 316.0);
    s.settle(2000);
    verify!(s.menu_open());
    s.tap_at(880.0, 680.0);
    s.settle(2000);
    verify!(!s.menu_open());
    compare!(s.menu_edits(), 1);
});

rdil_test!(ColorPickerPalette, menu_keys_move_then_return_picks, {
    let mut s = screen();
    call(&mut s, |k, cx, c, up| k.fn_focus_menu(cx, c, up));
    s.frames(1);
    key(&mut s, Key_Down); // opens it, on the first
    s.settle(2000);
    verify!(s.menu_open());
    key(&mut s, Key_Right);
    key(&mut s, Key_Down); // moves only
    compare!(s.menu_edits(), 0);
    compare!(s.menu_index(), -1);
    key(&mut s, Key_Return); // 1 + 5: Cyan
    s.settle(2000);
    verify!(!s.menu_open());
    compare!(s.menu_index(), 6);
    compare!(s.menu_edits(), 1);
    s.key(Key_Space, 0, " "); // opens again
    s.settle(2000);
    verify!(s.menu_open());
    key(&mut s, Key_Left);
    key(&mut s, Key_Escape); // closes, as it was
    s.settle(2000);
    verify!(!s.menu_open());
    compare!(s.menu_index(), 6);
    compare!(s.menu_edits(), 1);
});

rdil_test_main!();
