//! Controls review PASS 15 (2026-10-08), orthogonality of sizes and UX across the text-box
//! family and the rest: DIL's tests/regress/controls-1008c/controls_1008c_dtest.cpp against
//! screens/controls-1008c-probe.dil. The style-parity checks are gated on the material2 style's
//! metrics, as DIL's; the spin-box ripple case needs `--features grab`.

use rdil_test::screen::{Screen, ScreenOptions};
use rdil_test::{expect2, expect_compare, rdil_test, rdil_test_main};
use rdil_test_controls::style::controls_1008c_probe::ControlsProbe1008c;
use rdil_test_controls::style::theme::Theme as T;
use rdil_ui::generated::NoUp;
use rdil_ui::keys::*;
use rdil_ui::{Ctx, Cx};

type P = ControlsProbe1008c;
type S = Screen<P>;

fn screen() -> S {
    let mut s: S = Screen::with(ScreenOptions { width: 420.0, height: 1300.0, scale: 1.0, ..Default::default() });
    expect2!(s.settle(2000), "the screen settles");
    s
}

fn call(s: &mut S, f: fn(&mut P, &mut Cx, &Ctx, &mut NoUp)) {
    s.call_with(|k, cx, c| f(k, cx, c, &mut NoUp));
}

fn is_material2(cx: &Cx) -> bool {
    (T::button_inset(cx) as f32 - 6.0).abs() < 0.01
}

// The three text boxes stand the same height; a field written topInset: labelOverhang
// takes the label's overhang into its bounds.
rdil_test!(ControlsPass15, text_boxes_stand_the_same_height, {
    let mut s = screen();
    let (tf, tfc, sb, cb) = (s.rect("#tf"), s.rect("#tfc"), s.rect("#sb"), s.rect("#cb"));
    let (over, top, topc) = (s.tf_overhang() as f32, s.tf_top() as f32, s.tfc_top() as f32);
    let min_h = T::text_field_min_height(s.cx()) as f32;
    expect2!(top <= 0.01, format!("a plain TextField keeps no label overhang in its bounds (topInset {top})"));
    expect2!((tf.h - min_h).abs() <= 0.5, format!("a TextField is {} tall; textFieldMinHeight is {min_h}", tf.h));
    expect2!((sb.h - tf.h).abs() <= 0.5, format!("a SpinBox is {} tall, a TextField {}; the are both textFieldHeight", sb.h, tf.h));
    expect2!((cb.h - tf.h).abs() <= 0.5, format!("a ComboBox is {} tall, a TextField {}; the are both textFieldHeight", cb.h, tf.h));
    if T::text_field_floating_label(s.cx()) {
        expect2!(over > 0.5, format!("a floating label has an overhang to take in ({over})"));
        expect2!((topc - over).abs() <= 0.01, format!("the field written topInset: labelOverhang takes the whole overhang in ({topc} of {over})"));
        expect2!((tfc.h - (tf.h + topc)).abs() <= 0.5, format!("that field is {} tall: the plain one's {} plus the overhang {topc}", tfc.h, tf.h));
    } else {
        expect2!(over <= 0.01 && topc <= 0.01, format!("no floating label in this style: no overhang ({over})"));
    }
});

// A one-line TextArea is a TextField tall, its line where a field's sits.
rdil_test!(ControlsPass15, one_line_text_area_is_a_text_field_tall, {
    let mut s = screen();
    let (tf, ta) = (s.rect("#tf"), s.rect("#ta"));
    expect2!((ta.h - tf.h).abs() <= 1.0, format!("a one-line TextArea is {} tall; a TextField is {} (expected: both textFieldHeight)", ta.h, tf.h));
    let line = s.line_h() as f32;
    let min_h = T::text_field_min_height(s.cx()) as f32;
    let want = (T::text_field_padding_y(s.cx()) as f32).max((min_h - line) * 0.5);
    expect2!(line > 4.0, format!("a line of the editor's face measures ({line})"));
    expect2!((s.ta_top() as f32 - want).abs() <= 1.0, format!("the area's first line sits {} under its top; a field's line sits at {want} (line {line} in {min_h})", s.ta_top()));
});

// A SpinBox beside a TextField in a row is as tall as the field's box, tops lined up.
rdil_test!(ControlsPass15, spin_box_beside_a_text_field_matches_its_box, {
    let mut s = screen();
    let (tf, sb) = (s.rect("#rtf"), s.rect("#rsb"));
    let over = s.rtf_top() as f32;
    let (box_top, box_h) = (tf.y + over, tf.h - over);
    expect2!((sb.h - box_h).abs() <= 0.5, format!("in a row the SpinBox is {} tall beside a field box of {box_h} (field bounds {}, overhang {over}): it draws both 56", sb.h, tf.h));
    expect2!((sb.y - box_top).abs() <= 0.5, format!("in a row the SpinBox's top is at {}, the field's box top at {box_top}: the two outlines line up", sb.y));
});

// (material2) A SpinBox's -/+ square ripple is the 44 x 44 box inset 6 with 2 dp corners.
#[cfg(feature = "grab")]
rdil_test!(ControlsPass15, material2_spin_box_square_ripple_is_a_square, {
    let mut s = screen();
    if !is_material2(s.cx()) {
        return;
    }
    let sb = s.rect("#sb");
    let before = s.grab();
    expect2!(before.ok(), "the screen grabs");
    let sq_l = sb.x + sb.w - sb.h;
    let (cx, cy) = (sq_l + sb.h * 0.5, sb.y + sb.h * 0.5);
    s.press(0, cx, cy);
    s.frames(30); // ~480 ms: the 280 ms grow is over
    let during = s.grab();
    expect2!(during.ok(), "the pressed screen grabs");
    s.release(0, cx, cy);
    s.frames(40);
    let diff = |x: i32, y: i32| {
        let i = ((y * before.w + x) * 4) as usize;
        (0..3).map(|k| (i32::from(before.rgba[i + k]) - i32::from(during.rgba[i + k])).abs()).max().unwrap_or(0)
    };
    let map = |y: i32| -> String { (sq_l as i32..(sb.x + sb.w) as i32).map(|x| if diff(x, y) >= 3 { '#' } else { '.' }).collect() };
    let (top7, midrow) = (map(sb.y as i32 + 7), map(cy as i32));
    let mid = diff(cx as i32 + 6, cy as i32 + 6); // beside the +'s bars
    expect2!(mid >= 3, format!("the square's middle is tinted under the finger ({mid})"));
    let corner = diff((sb.x + sb.w) as i32 - 7, sb.y as i32 + 7);
    expect2!(corner >= 3, format!("the square's corner (7 in, 7 down) is tinted like the middle: changed by {corner} where the middle changed by {mid} -- the ripple is a 44 x 44 box with 2 dp corners (row 7 down: {top7})"));
    let edge = diff((sb.x + sb.w) as i32 - 2, cy as i32);
    expect2!(edge < 3, format!("the square's edge (2 in) is NOT tinted: changed by {edge} -- the ripple is inset 6 (middle row: {midrow}; row 7 down: {top7})"));
});

// (material2) Material ItemDelegate pads 16.
rdil_test!(ControlsPass15, material2_list_row_text_starts_sixteen_in, {
    let mut s = screen();
    if !is_material2(s.cx()) {
        return;
    }
    let (row, t) = (s.rect("#ld"), s.rect("text:'Alpha'"));
    expect2!(((t.x - row.x) - 16.0).abs() <= 1.0, format!("the row's text starts {} in; material2 ItemDelegate pads 16", t.x - row.x));
});

// (material2) A ComboBox's text starts where a TextField's does.
rdil_test!(ControlsPass15, material2_combo_box_text_starts_sixteen_in, {
    let mut s = screen();
    if !is_material2(s.cx()) {
        return;
    }
    let (cb, t) = (s.rect("#cb"), s.rect("text:'Small'"));
    let px = T::text_field_padding_x(s.cx()) as f32;
    expect2!(((t.x - cb.x) - px).abs() <= 1.0, format!("the combo box's text starts {} in; a TextField's starts {px} (expected: textFieldHorizontalPadding for both)", t.x - cb.x));
});

// A RoundButton with a label wider than its circle grows into a pill.
rdil_test!(ControlsPass15, round_button_grows_to_its_label, {
    let mut s = screen();
    let (rb, t) = (s.rect("#rb"), s.rect("text:'Settings'"));
    let size = s.rb_size() as f32;
    let want = t.w + 2.0 * T::round_button_padding(s.cx()) as f32 + 2.0 * T::button_inset(s.cx()) as f32;
    expect2!((rb.w - size.max(want)).abs() <= 1.5, format!("the round button is {} wide round a {} label (size {size}): the is the label plus padding and insets, {want}", rb.w, t.w));
    expect2!((rb.h - size).abs() <= 0.5, format!("the round button stays {size} tall ({})", rb.h));
});

// (material2) Material Tumbler is 60 x 200.
rdil_test!(ControlsPass15, material2_tumbler_is_two_hundred_tall, {
    let mut s = screen();
    if !is_material2(s.cx()) {
        return;
    }
    let t = s.rect("#tum");
    expect2!((t.h - 200.0).abs() <= 1.0, format!("the tumbler is {} tall; material2 Tumbler is 200", t.h));
    expect2!((t.w - 60.0).abs() <= 1.0, format!("the tumbler is {} wide; expected 60", t.w));
});

// A SpinBox is one tab stop, an editable one too.
rdil_test!(ControlsPass15, spin_box_is_one_tab_stop, {
    let mut s = screen();
    call(&mut s, |k, cx, c, up| k.fn_focus_before(cx, c, up));
    s.frames(3);
    expect2!(s.before_focused(), "the button before the spin box has focus");
    s.key(Key_Tab, 0, "");
    s.frames(3);
    expect2!(s.sbk_focused(), "one Tab from the button before lands on the SpinBox itself");
    s.key(Key_Up, 0, "");
    s.frames(3);
    expect_compare!(s.sbk_value(), 2);
    s.key(Key_Tab, 0, "");
    s.frames(3);
    expect2!(s.sbe_focused(), format!("a second Tab leaves the SpinBox for the editable one (plain spin box focused: {}, button after: {})", s.sbk_focused(), s.after_focused()));
    s.key(Key_Up, 0, "");
    s.frames(3);
    expect_compare!(s.sbe_value(), 2);
    s.key(Key_Tab, 0, "");
    s.frames(3);
    expect2!(s.after_focused(), format!("a third Tab leaves the editable SpinBox for the button after it (editable focused: {})", s.sbe_focused()));
});

// An editable SpinBox given focus types from its field and still steps on Up.
rdil_test!(ControlsPass15, editable_spin_box_steps_from_its_field, {
    let mut s = screen();
    call(&mut s, |k, cx, c, up| k.fn_focus_editable(cx, c, up));
    s.frames(3);
    expect2!(s.sbe_focused(), "the editable SpinBox shows focus");
    s.key(Key_Up, 0, "");
    s.frames(3);
    expect_compare!(s.sbe_value(), 2);
    s.key(Key_Down, 0, "");
    s.frames(3);
    expect_compare!(s.sbe_value(), 1);
});

// (material2) Material ToolTip font is 14.
rdil_test!(ControlsPass15, material2_tool_tip_type_is_fourteen, {
    let mut s = screen();
    if !is_material2(s.cx()) {
        return;
    }
    expect2!((s.tip_font_size() as f32 - 14.0).abs() <= 0.01, format!("the tip's type is {}; material2 tooltip font is 14 (medium)", s.tip_font_size()));
});

// (10) A centred field floats its label in the middle.
rdil_test!(ControlsPass15, floating_label_follows_the_text_alignment, {
    let mut s = screen();
    if !T::text_field_floating_label(s.cx()) {
        return;
    }
    let (f, l) = (s.rect("#tfm"), s.rect("text:'Mid'"));
    let (fc, lc) = (f.x + f.w * 0.5, l.x + l.w * 0.5);
    expect2!((lc - fc).abs() <= 2.0, format!("the centred field's label is centred at {lc}; the field's middle is {fc} (label {l:?}, field {f:?})"));
});

// (12) A RadioButton's label starts padding + ring + spacing in.
rdil_test!(ControlsPass15, radio_label_sits_after_the_ring, {
    let mut s = screen();
    let (r, t) = (s.rect("#rbtn"), s.rect("text:'Ring'"));
    let ring = T::radio_indicator_size(s.cx()) as f32;
    let want = T::indicator_padding(s.cx()) as f32 + ring + T::indicator_spacing(s.cx()) as f32;
    expect2!(((t.x - r.x) - want).abs() <= 1.0, format!("the radio's label starts {} in; padding + ring + spacing is {want} (ring {ring})", t.x - r.x));
});

// (14) A TabBar puts Theme.tabSpacing between its tabs.
rdil_test!(ControlsPass15, tab_bar_spaces_its_tabs, {
    let mut s = screen();
    let (a, b) = (s.rect("#tb1"), s.rect("#tb2"));
    let sp = T::tab_spacing(s.cx()) as f32;
    expect2!(((b.x - (a.x + a.w)) - sp).abs() <= 0.5, format!("the second tab starts {} after the first; Theme.tabSpacing is {sp}", b.x - (a.x + a.w)));
    if is_material2(s.cx()) {
        expect2!((sp - 1.0).abs() <= 0.01, "material2's tabSpacing is the 1");
    }
});

// (15, 16, 18) material2's small metrics.
rdil_test!(ControlsPass15, material2_small_metrics, {
    let mut s = screen();
    if !is_material2(s.cx()) {
        return;
    }
    expect2!((s.menu_margin() as f32).abs() <= 0.01, format!("a Menu's margin is {}; material2 Menu has margins 0", s.menu_margin()));
    expect2!((s.gb_spacing() as f32 - 6.0).abs() <= 0.01, format!("a GroupBox's title gap is {}; expected 6", s.gb_spacing()));
    expect2!((s.tb_spacing() as f32 - 6.0).abs() <= 0.01, format!("a ToolButton's spacing is {}; expected 6", s.tb_spacing()));
});

// (17) the touch Slider: a press moves nothing, the release sets the value.
rdil_test!(ControlsPass15, slider_tap_moves_on_release_only, {
    let mut s = screen();
    let r = s.rect("#sl3");
    let (px, py) = (r.x + r.w * 0.25, r.y + r.h * 0.5);
    s.press(0, px, py);
    s.frames(3);
    expect2!((s.sl3_value() as f32 - 0.5).abs() <= 0.001, format!("the press moved nothing: value {}", s.sl3_value()));
    s.release(0, px, py);
    s.frames(3);
    let (pad, h) = (T::slider_padding(s.cx()) as f32, T::handle_size(s.cx()) as f32);
    let room = r.w - h - 2.0 * pad;
    let want = (((px - r.x) - h * 0.5 - pad) / room).clamp(0.0, 1.0);
    expect2!((s.sl3_value() as f32 - want).abs() <= 0.03, format!("the release set the value where the finger was: {}, wanted {want}", s.sl3_value()));
});

// (17) A finger that goes ACROSS a slider scrolls the page; the value stays.
rdil_test!(ControlsPass15, slider_lets_a_drag_across_it_scroll_the_page, {
    let mut s = screen();
    let (v, r) = (s.rect("#svs"), s.rect("#sl2"));
    let (cx, cy) = (r.x + r.w * 0.5, r.y + r.h * 0.5);
    expect2!(cy > v.y && cy < v.y + v.h, format!("the slider is in view ({r:?} in {v:?})"));
    s.press(0, cx, cy);
    for dy in [12.0, 30.0, 60.0] {
        s.pointer_move(0, cx, cy - dy);
    }
    s.frames(5);
    expect2!(s.svs_offset() as f32 > 5.0, format!("the view scrolled under the finger: offset {}", s.svs_offset()));
    expect2!((s.sl2_value() as f32 - 0.5).abs() <= 0.001, format!("the slider's value stayed: {}", s.sl2_value()));
    s.release(0, cx, cy - 60.0);
    s.frames(5);
    expect2!((s.sl2_value() as f32 - 0.5).abs() <= 0.001, format!("...and stayed after the release: {}", s.sl2_value()));
});

// (17) A tap on a Dial turns nothing; a drag past the threshold does.
rdil_test!(ControlsPass15, dial_tap_turns_nothing, {
    let mut s = screen();
    let r = s.rect("#dl");
    let (px, py) = (r.x + r.w * 0.2, r.y + r.h * 0.8);
    s.press(0, px, py);
    s.frames(3);
    s.release(0, px, py);
    s.frames(3);
    expect2!((s.dl_value() as f32 - 0.5).abs() <= 0.001, format!("a tap turned nothing: value {}", s.dl_value()));
    s.press(0, px, py);
    s.pointer_move(0, px + 8.0, py - 8.0);
    s.pointer_move(0, px + 20.0, py - 30.0);
    s.frames(3);
    s.release(0, px + 20.0, py - 30.0);
    s.frames(3);
    expect2!((s.dl_value() as f32 - 0.5).abs() > 0.01, format!("a drag turned it: value {}", s.dl_value()));
});

// A pill-style Button given a height keeps a full round.
rdil_test!(ControlsPass15, pill_button_given_a_height_stays_a_pill, {
    let mut s = screen();
    if !T::button_full_round(s.cx()) {
        return;
    }
    let b = s.rect("#pill");
    let bg = b.h - 2.0 * s.pill_inset() as f32;
    expect2!((s.pill_radius() as f32 - bg * 0.5).abs() <= 0.5, format!("a {}-tall button's corner radius is {}; a pill on its {bg} background wants {}", b.h, s.pill_radius(), bg * 0.5));
});

rdil_test_main!();
