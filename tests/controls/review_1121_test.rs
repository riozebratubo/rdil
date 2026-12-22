//! Controls review 23 (2026-11-21) fixes: DIL's
//! tests/regress/controls-1121/controls_1121_dtest.cpp against
//! screens/controls-1121-probe.dil.

use rdil_test::screen::{Screen, ScreenOptions};
use rdil_test::{compare, rdil_test, rdil_test_main, verify};
use rdil_test_controls::style::color_dialog::ColorDialog;
use rdil_test_controls::style::color_picker::ColorPicker;
use rdil_test_controls::style::controls_1121_probe::Controls1121Probe;
use rdil_ui::generated::NoUp;
use rdil_ui::keys::*;
use rdil_ui::{popup, Color, Ctx, Cx, Rect};

type P = Controls1121Probe;
type S = Screen<P>;

fn screen() -> S {
    let mut s: S = Screen::with(ScreenOptions { width: 900.0, height: 900.0, scale: 1.0, ..Default::default() });
    s.frames(2);
    s
}

fn call(s: &mut S, f: fn(&mut P, &mut Cx, &Ctx, &mut NoUp)) {
    s.call_with(|k, cx, c| f(k, cx, c, &mut NoUp));
}

fn rgb(r: u8, g: u8, b: u8) -> u32 {
    Color::rgba(r, g, b, 255).v
}

fn near_rgb(got: Color, r: i32, g: i32, b: i32) -> bool {
    let v = got.v;
    let (gr, gg, gb) = ((v & 0xFF) as i32, ((v >> 8) & 0xFF) as i32, ((v >> 16) & 0xFF) as i32);
    let ok = (gr - r).abs() <= 1 && (gg - g).abs() <= 1 && (gb - b).abs() <= 1;
    if !ok {
        println!("  got {gr},{gg},{gb} want {r},{g},{b}");
    }
    ok
}

fn near(a: f64, b: f64, eps: f64) -> bool {
    if (a - b).abs() > eps {
        println!("  got {a} want {b}");
        return false;
    }
    true
}

fn type_hex(s: &mut S, t: &str) {
    let t = t.to_string();
    s.call_with(|k, cx, c| k.fn_type_hex(cx, c, &mut NoUp, t));
}

fn note_at(s: &mut S, x: f64, y: f64, high: bool) -> i32 {
    let mut n = -2;
    s.call_with(|k, cx, c| n = if high { k.fn_high_note_at(cx, c, &mut NoUp, x, y) } else { k.fn_note_at(cx, c, &mut NoUp, x, y) });
    n
}

/// The dialog's ColorPicker, reached through the dialog as DIL's driver does (`find` walks
/// the screen, not the open popups): its frame and its square's height.
fn dialog_picker(s: &mut S) -> (Rect, f32) {
    let dlg = s.find("#dlg").item();
    let mut out = (Rect::default(), 0.0);
    s.call_with(|_, cx, _| {
        let Some(comp) = dlg.and_then(|i| cx.tree.component_of(i)) else { return };
        let picker = comp.with(cx, |k, _| k.as_any_mut().downcast_mut::<ColorDialog>().map(|k| k.picker())).flatten();
        let Some(pc) = picker.and_then(|p| cx.tree.component_of(p)) else { return };
        let sq = pc.with(cx, |k, _| k.as_any_mut().downcast_mut::<ColorPicker>().map(|k| k.square_height() as f32)).flatten().unwrap_or(0.0);
        out = (picker.map_or(Rect::default(), |p| cx.tree.frame(p)), sq);
    });
    out
}

// ---- 1. ColorDialog: Cancel puts the colour back ----------------------------
rdil_test!(R23ColorDialog, cancel_restores_the_colour_it_opened_on, {
    let mut s = screen();
    compare!(s.dlg_sel().v, rgb(0, 0, 255));
    call(&mut s, |k, cx, c, up| k.fn_open_dlg(cx, c, up));
    s.settle(2000);
    verify!(s.dlg_open());
    let (r, sq) = dialog_picker(&mut s);
    s.tap_at(r.x + r.w * 0.5, r.y + 12.0 + sq * 0.5);
    s.frames(1);
    verify!(near_rgb(s.dlg_sel(), 64, 64, 191)); // live while open
    call(&mut s, |k, cx, c, up| k.fn_reject_dlg(cx, c, up));
    s.settle(2000);
    verify!(!s.dlg_open());
    compare!(s.dlg_sel().v, rgb(0, 0, 255)); // back
    call(&mut s, |k, cx, c, up| k.fn_open_dlg(cx, c, up));
    s.settle(2000);
    s.tap_at(r.x + r.w * 0.5, r.y + 12.0 + sq * 0.5);
    s.frames(1);
    call(&mut s, |k, cx, c, up| k.fn_accept_dlg(cx, c, up));
    s.settle(2000);
    verify!(near_rgb(s.dlg_sel(), 64, 64, 191));
});

rdil_test!(R23ColorDialog, escape_restores_too, {
    let mut s = screen();
    call(&mut s, |k, cx, c, up| k.fn_open_dlg(cx, c, up));
    s.settle(2000);
    let (r, sq) = dialog_picker(&mut s);
    s.tap_at(r.x + r.w * 0.25, r.y + 12.0 + sq * 0.25);
    s.frames(1);
    verify!(s.dlg_sel().v != rgb(0, 0, 255));
    s.key(Key_Escape, 0, "");
    s.settle(2000);
    verify!(!s.dlg_open());
    compare!(s.dlg_sel().v, rgb(0, 0, 255));
});

// ---- 2. The hex field ---------------------------------------------------------
rdil_test!(R23ColorInputs, hex_without_hash_short_and_names, {
    let mut s = screen();
    type_hex(&mut s, "ff0000");
    compare!(s.in_edits(), 1);
    verify!(near(s.in_s(), 1.0, 0.002) && near(s.in_l(), 0.5, 0.002) && near(s.in_a(), 1.0, 0.002));
    type_hex(&mut s, "#0f0");
    compare!(s.in_edits(), 2);
    verify!(near(s.in_h(), 1.0 / 3.0, 0.002) && near(s.in_l(), 0.5, 0.002));
    type_hex(&mut s, "8f00"); // short #argb: alpha 0x88
    compare!(s.in_edits(), 3);
    verify!(near(s.in_a(), f64::from(0x88) / 255.0, 0.002) && near(s.in_h(), 0.0, 0.002));
    type_hex(&mut s, " Teal "); // a name: its own colour, the alpha kept
    compare!(s.in_edits(), 4);
    verify!(near(s.in_h(), 0.5, 0.002) && near(s.in_l(), f64::from(0x80) / 255.0 * 0.5, 0.002) && near(s.in_a(), f64::from(0x88) / 255.0, 0.002));
    type_hex(&mut s, "transparent");
    compare!(s.in_edits(), 5);
    verify!(near(s.in_a(), 0.0, 0.002));
    type_hex(&mut s, "#teal"); // not a colour: nothing
    type_hex(&mut s, "nonsense");
    type_hex(&mut s, "#12345");
    compare!(s.in_edits(), 5);
});

// ---- 3. Palette: the rings' margin and the custom tick -------------------------
rdil_test!(R23Palette, inline_keeps_room_for_the_rings, {
    let s = screen();
    compare!(s.cust_w() as f32, 4.0 * 40.0 - 8.0 + 8.0);
    compare!(s.cust_h() as f32, 4.0 * 40.0 - 8.0 + 8.0);
    compare!(s.wrap_per_row(), 5);
});

rdil_test!(R23Palette, a_custom_colour_like_a_shown_one_ticks_the_custom_swatch, {
    let mut s = screen();
    // Red, simple's fourth: column 3 of the first row, 4 dp in.
    s.tap_at(400.0 + 4.0 + 3.0 * 40.0 + 16.0, 20.0 + 4.0 + 16.0);
    s.frames(1);
    compare!(s.cust_index(), 3);
    call(&mut s, |k, cx, c, up| k.fn_cust_open(cx, c, up)); // the dialog opens
    s.frames(4);
    verify!(popup::any_open(s.cx()));
    s.call_with(|k, cx, c| {
        let mut d = |cx: &mut Cx, f, a: &mut rdil_ui::Args| k.dil_fire_out(cx, c, f, a, &mut NoUp);
        popup::close_top(cx, &mut d);
    });
    s.frames(2);
    // The custom swatch holds red, as Red does: the keys onto it tick it.
    call(&mut s, |k, cx, c, up| k.fn_focus_cust2(cx, c, up));
    for _ in 0..3 {
        s.key(Key_Down, 0, "");
    }
    compare!(s.cust2_sel().v, rgb(255, 0, 0));
    compare!(s.cust2_index(), s.cust2_count()); // the "+" swatch, not Red
    s.tap_at(700.0 + 4.0 + 3.0 * 40.0 + 16.0, 250.0 + 4.0 + 16.0);
    s.frames(1);
    compare!(s.cust2_index(), 3);
});

// ---- 4. Picker keys -------------------------------------------------------------
rdil_test!(R23PickerKeys, slider_shift_steps_fine_home_end_page, {
    let mut s = screen();
    call(&mut s, |k, cx, c, up| k.fn_focus_slider(cx, c, up));
    s.key(Key_Right, ShiftModifier, "");
    verify!(near(s.slider_pos(), 0.5 + 1.0 / 360.0, 0.0001));
    s.key(Key_Right, 0, "");
    verify!(near(s.slider_pos(), 0.6 + 1.0 / 360.0, 0.0001));
    s.key(Key_Home, 0, "");
    verify!(near(s.slider_pos(), 0.0, 0.0001));
    s.key(Key_PageUp, 0, "");
    verify!(near(s.slider_pos(), 0.1, 0.0001));
    s.key(Key_End, 0, "");
    verify!(near(s.slider_pos(), 1.0, 0.0001));
});

rdil_test!(R23PickerKeys, square_shift_steps_fine_home_end_page, {
    let mut s = screen();
    call(&mut s, |k, cx, c, up| k.fn_focus_square(cx, c, up));
    s.key(Key_Up, ShiftModifier, "");
    verify!(near(s.sq_s(), 0.51, 0.0001));
    s.key(Key_Left, ShiftModifier, "");
    verify!(near(s.sq_l(), 0.49, 0.0001));
    s.key(Key_PageDown, 0, "");
    verify!(near(s.sq_s(), 0.41, 0.0001));
    s.key(Key_End, 0, "");
    verify!(near(s.sq_l(), 1.0, 0.0001));
    s.key(Key_Home, 0, "");
    verify!(near(s.sq_l(), 0.0, 0.0001));
});

rdil_test!(R23ColorPicker, the_square_is_12_dp_in, {
    let mut s = screen();
    // 300 wide at (0, 160): the square 12..288 across, 172..272 down.
    s.tap_at(150.0, 222.0);
    s.frames(1);
    verify!(near_rgb(s.cp_sel(), 191, 64, 64));
});

// ---- 6/7. TimePicker, TimeSpinner -------------------------------------------------
rdil_test!(R23TimePicker, the_corners_do_not_pick_the_face_does, {
    let mut s = screen();
    let d = s.tp_dial_size() as f32;
    let hb = s.rect("#tp");
    // The dial is under the 80 dp boxes and 20 dp of spacing.
    let (dx, dy) = (hb.x + (hb.w - d) * 0.5, hb.y + 100.0);
    s.tap_at(dx + 4.0, dy + 4.0); // the top-left corner, outside the circle
    s.frames(1);
    compare!(s.tp_hour(), 7);
    verify!(s.tp_mode() == "hour");
    s.tap_at(dx + d * 0.5 + (d * 0.5 - 30.0), dy + d * 0.5); // three o'clock, outer ring
    s.frames(1);
    compare!(s.tp_hour(), 3);
    verify!(s.tp_mode() == "minute");
});

rdil_test!(R23TimePicker, keyboard_boxes_write_two_digits, {
    let mut s = screen();
    call(&mut s, |k, cx, c, up| k.fn_tp_keyboard(cx, c, up));
    s.frames(2);
    compare!(s.find_all("SpinBox{displayText='07'}").len(), 1);
    compare!(s.find_all("SpinBox{displayText='05'}").len(), 1);
});

rdil_test!(R23TimeSpinner, am_pm_keeps_one_width, {
    let mut s = screen();
    let am = s.ts_w() as f32;
    call(&mut s, |k, cx, c, up| k.fn_ts_pm(cx, c, up));
    s.frames(2);
    compare!(s.ts_w() as f32, am);
});

// ---- 8. PianoKeyboard ----------------------------------------------------------
rdil_test!(R23Piano, note_at_by_arithmetic, {
    let mut s = screen();
    for (x, y, want) in [(10.0, 90.0, 60), (20.0, 30.0, 61), (26.0, 30.0, 61), (27.0, 30.0, 62), (60.0, 30.0, 65), (140.0, 30.0, 72), (160.0, 30.0, 73), (270.0, 90.0, 83), (279.0, 30.0, 83)] {
        compare!(note_at(&mut s, x, y, false), want);
    }
});

rdil_test!(R23Piano, nothing_past_midi_127, {
    let mut s = screen();
    for (x, y, want) in [(10.0, 90.0, 120), (90.0, 90.0, 127), (110.0, 90.0, -1), (100.0, 30.0, -1), (80.0, 30.0, 126)] {
        compare!(note_at(&mut s, x, y, true), want);
    }
});

// ---- 9. ToastManager -----------------------------------------------------------
rdil_test!(R23Toast, repeats_merge_and_five_wait_at_most, {
    let mut s = screen();
    compare!(s.toast_cap() as f32, 0.0); // 30 dp wide: no negative cap
    call(&mut s, |k, cx, c, up| k.fn_toast_same(cx, c, up));
    compare!(s.toast_count(), 1);
    call(&mut s, |k, cx, c, up| k.fn_toast_many(cx, c, up));
    compare!(s.toast_count(), 6); // one showing, five waiting
});

// ---- 4. CodeView ---------------------------------------------------------------
rdil_test!(R23CodeView, keys_select_lines_and_ranges, {
    let mut s = screen();
    call(&mut s, |k, cx, c, up| k.fn_focus_code(cx, c, up));
    s.key(Key_Down, 0, ""); // nothing selected: the first line in view
    compare!(s.cv_sel(), 1);
    s.key(Key_Down, 0, "");
    compare!(s.cv_sel(), 2);
    s.key(Key_Down, ShiftModifier, "");
    s.key(Key_Down, ShiftModifier, "");
    compare!(s.cv_first(), 2);
    compare!(s.cv_last(), 4);
    let mut t = String::new();
    s.call_with(|k, cx, c| t = k.fn_cv_text(cx, c, &mut NoUp));
    verify!(t == "two\nthree\n\t\tfour");
    s.key(Key_Escape, 0, "");
    compare!(s.cv_first(), 4);
    compare!(s.cv_last(), 4);
    s.key(0x41, ControlModifier, ""); // Ctrl+A
    compare!(s.cv_first(), 1);
    compare!(s.cv_last(), 5);
    s.key(Key_Home, 0, "");
    compare!(s.cv_first(), 1);
    compare!(s.cv_last(), 1);
    s.key(Key_End, ShiftModifier, "");
    compare!(s.cv_last(), 5);
    call(&mut s, |k, cx, c, up| k.fn_cv_set_selected(cx, c, up)); // the app's own write
    compare!(s.cv_first(), 2);
    compare!(s.cv_last(), 2);
});

rdil_test!(R23CodeView, wide_characters_widen_the_row, {
    let mut s = screen();
    s.frames(2);
    compare!(s.cv_longest(), 32); // sixteen 漢字 pairs
    // The rows say how wide they draw, and the row is at least that wide.
    verify!(s.cv_widest() as f32 > 0.0);
    verify!(s.cv_row_width() as f32 >= s.cv_widest() as f32);
});

rdil_test_main!();
