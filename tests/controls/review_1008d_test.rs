//! Controls review PASS 16 (2026-10-08), orthogonality of sizes and UX: DIL's
//! tests/regress/controls-1008d/controls_1008d_dtest.cpp against
//! screens/controls-1008d-probe.dil. The style-parity checks are gated on the material2
//! style's metrics, as DIL's; the picture checks need `--features grab`.

use rdil_test::screen::{Screen, ScreenOptions};
use rdil_test::{expect2, expect_compare, rdil_test, rdil_test_main};
use rdil_test_controls::style::controls_1008d_probe::ControlsProbe1008d;
use rdil_test_controls::style::theme::Theme as T;
use rdil_ui::generated::NoUp;
use rdil_ui::keys::*;
use rdil_ui::{Ctx, Cx};

type P = ControlsProbe1008d;
type S = Screen<P>;

fn screen() -> S {
    let mut s: S = Screen::with(ScreenOptions { width: 420.0, height: 1000.0, scale: 1.0, ..Default::default() });
    expect2!(s.settle(2000), "the screen settles");
    s
}

fn call(s: &mut S, f: fn(&mut P, &mut Cx, &Ctx, &mut NoUp)) {
    s.call_with(|k, cx, c| f(k, cx, c, &mut NoUp));
}

fn is_material2(cx: &Cx) -> bool {
    (T::button_inset(cx) as f32 - 6.0).abs() < 0.01
}

// A DelayButton stands as tall as a Button with the same label.
rdil_test!(ControlsPass16, delay_button_stands_as_tall_as_a_button, {
    let mut s = screen();
    let (bt, db) = (s.rect("#bt"), s.rect("#db"));
    expect2!((db.h - bt.h).abs() <= 0.5, format!("a DelayButton is {} tall beside a Button of {} with the same label (Button {bt:?}, DelayButton {db:?})", db.h, bt.h));
    let rb = s.rect("#rbt");
    expect2!(rb.h >= bt.h - 0.5, format!("a RoundButton ({}) is at least a Button tall ({})", rb.h, bt.h));
});

// A text box given a large face grows with it.
rdil_test!(ControlsPass16, text_boxes_grow_with_their_font, {
    let mut s = screen();
    let (tf, cb, sb, ta) = (s.rect("#tfl"), s.rect("#cbl"), s.rect("#sbl"), s.rect("#tal"));
    let pad_y = T::text_field_padding_y(s.cx()) as f32;
    let want_tf = 48.0 + s.tfl_pad_y() as f32;
    let want_box = 48.0 + 2.0 * pad_y;
    expect2!(tf.h >= want_tf - 0.5, format!("a TextField with a 48 px face is {} tall; its line and paddings want {want_tf}", tf.h));
    expect2!(cb.h >= want_box - 0.5, format!("a ComboBox with a 48 px face is {} tall; its line and paddings want {want_box}", cb.h));
    expect2!(sb.h >= want_box - 0.5, format!("a SpinBox with a 48 px face is {} tall; its line and paddings want {want_box}", sb.h));
    expect2!(ta.h >= want_box - 0.5, format!("a TextArea with a 48 px face is {} tall; its line and paddings want {want_box}", ta.h));
});

// A SwipeDelegate is an AbstractButton: Tab reaches it and Space clicks it.
rdil_test!(ControlsPass16, swipe_delegate_takes_tab_and_space, {
    let mut s = screen();
    call(&mut s, |k, cx, c, up| k.fn_focus_sdb(cx, c, up));
    s.frames(3);
    expect2!(s.sdb_focused(), "the button before the row has focus");
    s.key(Key_Tab, 0, "");
    s.frames(3);
    expect2!(s.sd_focused(), format!("one Tab from the button before lands on the SwipeDelegate (button after: {})", s.sda_focused()));
    s.key(Key_Space, 0, " ");
    s.frames(3);
    expect_compare!(s.sd_clicks(), 1);
    s.key(Key_Tab, 0, "");
    s.frames(3);
    expect2!(s.sda_focused(), "a second Tab leaves the row for the button after it");
});

// the editable ComboBox: Return on text that names no row sets currentIndex -1 and keeps
// the typed text.
rdil_test!(ControlsPass16, editable_combo_box_unknown_text_clears_the_index, {
    let mut s = screen();
    expect2!(s.cme_edit() == "Lisbon", "editText starts as the current row's");
    let r = s.rect("#cme");
    s.tap_at(r.x + 30.0, r.y + r.h * 0.5);
    s.frames(10);
    s.key(Key_End, 0, "");
    for _ in 0..6 {
        s.key(Key_Backspace, 0, "");
    }
    s.type_text("nowhere");
    s.key(Key_Return, 0, "");
    s.frames(10);
    expect_compare!(s.cme_acc(), 1);
    expect2!(s.cme_idx() == -1, format!("after Return on text no row has, currentIndex is {}; expected -1", s.cme_idx()));
    expect2!(s.cme_edit() == "nowhere", format!("the typed text stays in the field: '{}'", s.cme_edit()));
    expect2!(s.cme_text().is_empty(), format!("currentText is empty with no current row: '{}'", s.cme_text()));
});

// A MenuBarItem's type is the menu's.
rdil_test!(ControlsPass16, menu_bar_item_type_is_the_menus, {
    let mut s = screen();
    let want = T::menu_font_size(s.cx()) as f32;
    expect2!((s.mbi_font() as f32 - want).abs() <= 0.01, format!("a MenuBarItem's type is {}; the menu's (Theme.menuFontSize) is {want}", s.mbi_font()));
});

// (material2) CheckDelegate and SwipeDelegate read the ListView font (16).
rdil_test!(ControlsPass16, material2_check_and_swipe_rows_read_sixteen, {
    let mut s = screen();
    if !is_material2(s.cx()) {
        return;
    }
    expect2!((s.idl_font() as f32 - 14.0).abs() <= 0.01, format!("an ItemDelegate's type is {}; the ItemView font is 14", s.idl_font()));
    expect2!((s.cdl_font() as f32 - 16.0).abs() <= 0.01, format!("a CheckDelegate's type is {}; the ListView font is 16", s.cdl_font()));
    expect2!((s.sd_font() as f32 - 16.0).abs() <= 0.01, format!("a SwipeDelegate's type is {}; the ListView font is 16", s.sd_font()));
});

// A TabButton written with a width keeps it; the others share the rest.
rdil_test!(ControlsPass16, tab_button_keeps_a_written_width, {
    let mut s = screen();
    let (bar, a, b, c) = (s.rect("#tbx"), s.rect("#tx1"), s.rect("#tx2"), s.rect("#tx3"));
    let rest = (bar.w - 60.0 - 2.0 * T::tab_spacing(s.cx()) as f32) * 0.5;
    expect2!((a.w - 60.0).abs() <= 0.5, format!("the tab written width: 60 is {} wide (it keeps a tab's own width)", a.w));
    expect2!((b.w - rest).abs() <= 1.0 && (c.w - rest).abs() <= 1.0, format!("the other two share the rest: {} and {}, wanted {rest}", b.w, c.w));
});

// A ComboBox's list rows are MenuItem tall.
rdil_test!(ControlsPass16, combo_rows_are_menu_item_tall, {
    let mut s = screen();
    let want = T::menu_item_height(s.cx()) as f32;
    expect2!((s.cbl_row() as f32 - want).abs() <= 0.01, format!("a combo box's rows are {} tall; a MenuItem is {want} (the delegate is a MenuItem)", s.cbl_row()));
});

// A TextArea floats its label as a TextField does, where the style floats one.
rdil_test!(ControlsPass16, text_area_floats_its_label_like_a_field, {
    let mut s = screen();
    if !T::text_field_floating_label(s.cx()) {
        return;
    }
    let (ta, l) = (s.rect("#tfa"), s.rect("text:'Notes'"));
    let over = s.tfa_overhang() as f32;
    expect2!(over > 0.5, format!("a text area with a label has an overhang ({over})"));
    expect2!((s.tfa_top_inset() as f32).abs() <= 0.01, format!("standing alone it takes no inset ({})", s.tfa_top_inset()));
    expect2!(((l.y + l.h * 0.5) - ta.y).abs() <= 2.0, format!("the label's middle rides the box's top edge: label centre {}, box top {} (label {l:?}, area {ta:?})", l.y + l.h * 0.5, ta.y));
    let min_h = T::text_field_min_height(s.cx()) as f32;
    expect2!((ta.h - min_h).abs() <= 1.0, format!("a one-line area with a floated label is {} tall (textFieldMinHeight {min_h})", ta.h));
});

#[cfg(feature = "grab")]
mod pictures {
    use super::*;
    use rdil_test::grab::Bitmap;

    /// The biggest RGB difference between two same-sized crops, and how many pixels differ
    /// by 6 or more.
    fn crop_diff(a: &Bitmap, b: &Bitmap) -> (i32, i32) {
        if !a.ok() || !b.ok() || a.w != b.w || a.h != b.h {
            return (-1, 0);
        }
        let (mut worst, mut changed) = (0, 0);
        for i in (0..a.rgba.len()).step_by(4) {
            let d = (0..3).map(|k| (i32::from(a.rgba[i + k]) - i32::from(b.rgba[i + k])).abs()).max().unwrap_or(0);
            worst = worst.max(d);
            if d >= 6 {
                changed += 1;
            }
        }
        (worst, changed)
    }

    /// How many pixels of a rect differ by 12 or more between two whole-screen grabs.
    fn rect_changed(a: &Bitmap, b: &Bitmap, x0: i32, y0: i32, x1: i32, y1: i32) -> i32 {
        let mut n = 0;
        for y in y0.max(0)..y1.min(a.h.min(b.h)) {
            for x in x0.max(0)..x1.min(a.w.min(b.w)) {
                let (i, j) = (((y * a.w + x) * 4) as usize, ((y * b.w + x) * 4) as usize);
                if (0..3).any(|k| (i32::from(a.rgba[i + k]) - i32::from(b.rgba[j + k])).abs() >= 12) {
                    n += 1;
                }
            }
        }
        n
    }

    // A checkable ToolButton, and a checkable flat Button, look checked.
    rdil_test!(ControlsPass16, checkable_tool_button_looks_checked, {
        let mut s = screen();
        let nb0 = s.grab_of("#nbc");
        expect2!(nb0.ok(), "the raised button grabs");
        let (tb_ink0, tb_fill0) = (s.tbc_ink().v, s.tbc_fill().v);
        let (fb_ink0, fb_fill0) = (s.fbc_ink().v, s.fbc_fill().v);
        let (nb_ink0, nb_fill0) = (s.nbc_ink().v, s.nbc_fill().v);
        call(&mut s, |k, cx, c, up| k.fn_check_both(cx, c, up));
        expect2!(s.settle(2000), "the screen settles after the check");
        expect2!(s.tbc_checked(), "the tool button is checked");
        let nb1 = s.grab_of("#nbc");
        let (nbd, nbn) = crop_diff(&nb0, &nb1);
        let inks = format!(
            " [tool ink {tb_ink0:08x} -> {:08x} fill {tb_fill0:08x} -> {:08x}; flat ink {fb_ink0:08x} -> {:08x} fill {fb_fill0:08x} -> {:08x}; raised ink {nb_ink0:08x} -> {:08x} fill {nb_fill0:08x} -> {:08x}]",
            s.tbc_ink().v, s.tbc_fill().v, s.fbc_ink().v, s.fbc_fill().v, s.nbc_ink().v, s.nbc_fill().v
        );
        expect2!(nb_ink0 != s.nbc_ink().v || nb_fill0 != s.nbc_fill().v, format!("the control: a checked raised Button changes its ink or its fill{inks}"));
        if nb_fill0 != s.nbc_fill().v {
            expect2!(nbd >= 12 && nbn >= 4, format!("...and its new fill is drawn (biggest change {nbd} in {nbn} pixels)"));
        }
        expect2!(tb_ink0 != s.tbc_ink().v || tb_fill0 != s.tbc_fill().v, format!("a checked ToolButton changes its ink or its fill (material2: accent label; M3: filled){inks}"));
        expect2!(fb_ink0 != s.fbc_ink().v || fb_fill0 != s.fbc_fill().v, format!("a checked flat Button changes its ink or its fill{inks}"));
    });

    // A TextArea taller than its box scrolls inside it and shows a bar while the text moves,
    // then the bar fades.
    rdil_test!(ControlsPass16, text_area_taller_than_its_box_scrolls_and_shows_a_bar, {
        let mut s = screen();
        call(&mut s, |k, cx, c, up| k.fn_fill_areas(cx, c, up));
        s.frames(5);
        let ta = s.rect("#tao");
        let before = s.grab();
        expect2!(before.ok(), "the screen grabs");
        let (cx, cy) = (ta.x + ta.w * 0.5, ta.y + ta.h * 0.5);
        s.wheel(cx, cy, 0.0, -1.0);
        s.wheel(cx, cy, 0.0, -1.0);
        s.frames(3);
        let during = s.grab();
        let (x0, x1) = ((ta.x + ta.w) as i32 - 9, (ta.x + ta.w) as i32 - 1);
        let (y0, y1) = (ta.y as i32 + 4, (ta.y + ta.h) as i32 - 4);
        let bar_on = rect_changed(&before, &during, x0, y0, x1, y1);
        expect2!(bar_on >= 10, format!("a scroll bar shows along the box's right edge while the text moves: {bar_on} pixels changed in the edge strip"));
        s.advance(3500);
        let after = s.grab();
        let bar_off = rect_changed(&during, &after, x0, y0, x1, y1);
        expect2!(bar_off >= 10, format!("the bar is gone once the text rests: {bar_off} strip pixels changed back (none would mean it stayed)"));
    });

    // A TextArea that is a bare ScrollView's one child lends the view its bar, and insets
    // itself by its label's overhang.
    rdil_test!(ControlsPass16, text_area_in_a_bare_scroll_view_lends_it_the_bar, {
        let mut s = screen();
        call(&mut s, |k, cx, c, up| k.fn_fill_areas(cx, c, up));
        s.frames(5);
        expect2!((s.tab2_top_inset() as f32 - s.tab2_overhang() as f32).abs() <= 0.01, format!("in a view the area takes its overhang into its bounds: topInset {}, overhang {}", s.tab2_top_inset(), s.tab2_overhang()));
        let sv = s.rect("#svb");
        let before = s.grab();
        let (cx, cy) = (sv.x + sv.w * 0.5, sv.y + sv.h * 0.5);
        s.wheel(cx, cy, 0.0, -1.0);
        s.wheel(cx, cy, 0.0, -1.0);
        s.frames(3);
        expect2!(s.svb_offset() as f32 > 5.0, format!("the view scrolled the area: offset {}", s.svb_offset()));
        let during = s.grab();
        let (x0, x1) = ((sv.x + sv.w) as i32 - 9, (sv.x + sv.w) as i32 - 1);
        let (y0, y1) = (sv.y as i32 + 4, (sv.y + sv.h) as i32 - 4);
        let bar_on = rect_changed(&before, &during, x0, y0, x1, y1);
        expect2!(bar_on >= 10, format!("the view shows the area's bar along its right edge while it scrolls: {bar_on} pixels changed in the edge strip"));
        s.advance(3500);
        let after = s.grab();
        let bar_off = rect_changed(&during, &after, x0, y0, x1, y1);
        expect2!(bar_off >= 10, format!("the bar is gone once the view rests: {bar_off} strip pixels changed back"));
    });
}

rdil_test_main!();
