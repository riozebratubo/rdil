//! Controls review PASS 21 (2026-10-21), the containers and the controls passes 18-20 did
//! not read for logic: DIL's tests/regress/controls-1021e/controls_1021e_dtest.cpp against
//! screens/controls-1021e-probe.dil.

use rdil_test::screen::{Screen, ScreenOptions};
use rdil_test::{expect2, rdil_test, rdil_test_main};
use rdil_test_controls::style::controls_1021e_probe::{ControlsProbe1021e, ControlsProbe1021eFix};
use rdil_ui::generated::NoUp;
use rdil_ui::keys::*;
use rdil_ui::{Component, Ctx, Cx};

fn screen<T: Component>() -> Screen<T> {
    let mut s: Screen<T> = Screen::with(ScreenOptions { width: 640.0, height: 700.0, scale: 1.0, dt: 1.0 / 60.0, ..Default::default() });
    expect2!(s.settle(2000), "the screen settles");
    s
}

fn call<T: Component>(s: &mut Screen<T>, f: fn(&mut T, &mut Cx, &Ctx, &mut NoUp)) {
    s.call_with(|k, cx, c| f(k, cx, c, &mut NoUp));
}

type P = ControlsProbe1021e;

rdil_test!(ControlsPass21, split_view_orientation_flip_stacks_panes, {
    let mut s = screen::<P>();
    let a0 = s.rect("#sp1");
    expect2!((a0.w - 100.0).abs() <= 1.0, format!("horizontal: the first pane is {} wide; it asked for 100", a0.w));
    call(&mut s, |k, cx, c, up| k.fn_split_vertical(cx, c, up));
    s.settle(2000);
    let (a, b) = (s.rect("#sp1"), s.rect("#sp2"));
    expect2!((a.w - 300.0).abs() <= 1.0 && (a.h - 60.0).abs() <= 1.0 && b.y >= a.y + a.h - 0.5, format!("orientation Dil.Vertical at run time: first pane {a:?}, second {b:?}; want the first 300 x 60 with the second under it"));
});

rdil_test!(ControlsPass21, split_view_takes_preferred_size_after_flip, {
    let mut s = screen::<P>();
    call(&mut s, |k, cx, c, up| k.fn_split_vertical(cx, c, up));
    s.settle(2000);
    call(&mut s, |k, cx, c, up| k.fn_split_ask(cx, c, up));
    s.settle(2000);
    let a = s.rect("#sp1");
    expect2!((a.h - 120.0).abs() <= 1.0, format!("after the flip, sp1.SplitView.preferredHeight = 120: the pane is {a:?}; want 120 tall"));
});

rdil_test!(ControlsPass21, page_spacing_between_header_and_content, {
    let mut s = screen::<P>();
    let (h, c) = (s.rect("#pgHead"), s.rect("#pgBody"));
    expect2!((c.y - (h.y + h.h + 10.0)).abs() <= 0.5, format!("Page {{ spacing: 10 }}: header {h:?}, content {c:?}; it puts the content 10 under the header"));
});

rdil_test!(ControlsPass21, group_box_content_fills_given_height, {
    let mut s = screen::<P>();
    let (g, c) = (s.rect("#gb"), s.rect("#gbBody"));
    let want = g.y + g.h - s.gb_bottom_pad() as f32;
    expect2!((c.y + c.h - want).abs() <= 1.0, format!("GroupBox {{ height: 200 }}: box {g:?}, content {c:?}; want the content to end at {want} (the box less its bottom padding)"));
});

rdil_test!(ControlsPass21, pane_content_fills_given_height, {
    let mut s = screen::<P>();
    let (g, c) = (s.rect("#pn"), s.rect("#pnBody"));
    let want = g.y + g.h - s.pn_bottom_pad() as f32;
    expect2!((c.y + c.h - want).abs() <= 1.0, format!("Pane {{ height: 200 }}: box {g:?}, content {c:?}; want it to end at {want}"));
});

rdil_test!(ControlsPass21, text_field_floating_label_stays_inside, {
    let mut s = screen::<P>();
    if !s.floats() {
        return; // this style floats no label: skipped
    }
    let (f, l) = (s.rect("#tf"), s.rect("text:'Search for books, authors and series'"));
    let edge = f.x + f.w - s.tf_right_pad() as f32;
    expect2!(l.x + l.w <= edge + 0.5, format!("a 150 wide TextField's resting label is {l:?}, ending at {}; the field's text room ends at {edge} (it elides it there)", l.x + l.w));
});

rdil_test!(ControlsPass21, round_button_short_label_is_size_tall, {
    let mut s = screen::<P>();
    let r = s.rect("#rb");
    let size = s.rb_size() as f32;
    expect2!((r.h - size).abs() <= 0.5 && (r.w - size).abs() <= 0.5, format!("RoundButton {{ text: \"+\" }} is {r:?}; want {size} square (its size)"));
});

// ---- the fixes' own checks -----------------------------------------------------------

type Fix = ControlsProbe1021eFix;

rdil_test!(ControlsPass21Fix, menu_bar_item_opens_its_menu, {
    let mut s = screen::<Fix>();
    s.tap("#mbFile");
    s.settle(2000);
    expect2!(s.file_open(), "a MenuBarItem with no onClicked, tapped: its Menu is open");
});

rdil_test!(ControlsPass21Fix, menu_bar_hover_switches_menus, {
    let mut s = screen::<Fix>();
    s.tap("#mbFile");
    s.settle(2000);
    let e = s.rect("#mbEdit");
    s.hover(e.x + e.w * 0.5 - 6.0, e.y + e.h * 0.5);
    s.hover(e.x + e.w * 0.5, e.y + e.h * 0.5);
    s.settle(2000);
    expect2!(s.edit_hover(), format!("the mouse over Edit: hovered {}", s.edit_hover()));
    expect2!(s.edit_open() && !s.file_open(), format!("File open, the mouse onto Edit: edit open {}, file open {}; want Edit's menu in File's place", s.edit_open(), s.file_open()));
});

rdil_test!(ControlsPass21Fix, menu_bar_arrows_move_between_menus, {
    let mut s = screen::<Fix>();
    s.tap("#mbFile");
    s.settle(2000);
    s.key(Key_Right, 0, "");
    s.settle(2000);
    expect2!(s.edit_open() && !s.file_open() && s.edit_index() == 0, format!("Right in File's menu: edit open {}, file open {}, edit row {}; want Edit's menu, first row lit", s.edit_open(), s.file_open(), s.edit_index()));
    s.key(Key_Left, 0, "");
    s.settle(2000);
    expect2!(s.file_open() && !s.edit_open(), "Left back: File's menu again");
});

rdil_test!(ControlsPass21Fix, alt_and_f10_put_keys_on_bar, {
    let mut s: Screen<Fix> = Screen::with(ScreenOptions { width: 640.0, height: 700.0, scale: 1.0, dt: 1.0 / 60.0, ..Default::default() });
    s.frames(20);
    call(&mut s, |k, cx, c, up| k.fn_focus_field(cx, c, up));
    expect2!(s.fld_focus(), "the field has the keyboard");
    s.key_down(Key_Alt, AltModifier, "");
    s.key_up(Key_Alt, 0, "");
    s.frames(20);
    expect2!(s.file_focus(), format!("Alt tapped: the keyboard on File ({})", s.file_focus()));
    s.key(Key_Right, 0, "");
    s.frames(20);
    expect2!(s.edit_focus(), format!("Right on the bar: the keyboard on Edit ({})", s.edit_focus()));
    s.key(Key_Escape, 0, "");
    s.frames(20);
    expect2!(s.fld_focus() && !s.edit_focus(), format!("Escape on the bar: the field has the keyboard back ({})", s.fld_focus()));
    s.key(Key_F10, 0, "");
    s.frames(20);
    expect2!(s.file_focus(), format!("F10: the keyboard on File ({})", s.file_focus()));
    s.key(Key_Down, 0, "");
    s.frames(20);
    expect2!(s.file_open(), "Down on File: its menu open");
    s.key(Key_Escape, 0, "");
    s.frames(20);
    expect2!(!s.file_open() && s.fld_focus(), format!("Escape in the menu: closed ({}), the field has the keyboard back ({})", !s.file_open(), s.fld_focus()));
    // Ctrl held with Alt is no tap (AltGr).
    s.key_down(Key_Alt, AltModifier | ControlModifier, "");
    s.key_up(Key_Alt, ControlModifier, "");
    s.frames(20);
    expect2!(s.fld_focus(), "Ctrl+Alt let go: the field keeps the keyboard");
});

rdil_test!(ControlsPass21Fix, tab_buttons_outside_a_bar_are_exclusive, {
    let mut s = screen::<Fix>();
    s.tap("#tx2");
    s.settle(2000);
    expect2!(s.tx2_on() && !s.tx1_on(), format!("Two tapped: one {}, two {}; want only Two", s.tx1_on(), s.tx2_on()));
    s.tap("#tx2");
    s.settle(2000);
    expect2!(s.tx2_on(), "Two tapped again stays on");
});

rdil_test!(ControlsPass21Fix, group_box_takes_background_element, {
    let mut s = screen::<Fix>();
    let (g, b) = (s.rect("#gbx"), s.rect("#gbxBg"));
    expect2!(b.w > 290.0 && b.y > g.y && (b.y + b.h - (g.y + g.h)).abs() <= 1.0, format!("GroupBox {{ background: Rectangle }}: box {g:?}, background {b:?}; want it under the title, to the box's foot"));
});

// Found while fixing: a Menu opened by a click heard no keys in a screen whose input
// session is not the main window's.
rdil_test!(ControlsPass21Fix, menu_opened_by_click_hears_arrows, {
    let mut s = screen::<Fix>();
    s.tap("#plainBtn");
    s.settle(2000);
    s.key(Key_Down, 0, "");
    s.settle(2000);
    expect2!(s.plain_open() && s.plain_index() == 0, format!("Button tapped, its Menu open ({}), Down: row {}; want 0", s.plain_open(), s.plain_index()));
});

rdil_test_main!();
