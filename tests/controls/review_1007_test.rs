//! Controls review PASS 6 (2026-10-07): DIL's tests/regress/controls-1007/controls_1007_dtest.cpp
//! and controls_1007_e2e_dtest.cpp, against screens/controls-1007-probe.dil and
//! controls-1007-e2e.dil. Each check states the expected behaviour. (The review's build_app.ps1 /
//! compile_apps.sh built whole apps: not a controls test.)

use rdil_test::screen::{Screen, ScreenOptions};
use rdil_test::{expect2, expect_compare, rdil_test, rdil_test_main};
use rdil_test_controls::style::controls_1007_e2e::ControlsProbe1007E2e;
use rdil_test_controls::style::controls_1007_probe::ControlsProbe1007;
use rdil_ui::generated::{Kind, NoUp};
use rdil_ui::keys::*;
use rdil_ui::{Ctx, Cx, ItemId, Rect};

type P = ControlsProbe1007;
type S = Screen<P>;

fn opts(scale: f32) -> ScreenOptions {
    ScreenOptions { width: 420.0, height: 900.0, scale, ..Default::default() }
}

fn screen() -> S {
    let mut s: S = Screen::with(opts(1.0));
    expect2!(s.settle(2000), "the screen settles");
    s
}

fn rs(r: Rect) -> String {
    format!("({},{} {}x{})", r.x, r.y, r.w, r.h)
}

fn call(s: &mut S, f: fn(&mut P, &mut Cx, &Ctx, &mut NoUp)) {
    s.call_with(|k, cx, c| f(k, cx, c, &mut NoUp));
}

fn settles(s: &mut S, what: &str) {
    expect2!(s.settle(2000), what);
}

fn kids(cx: &Cx, it: ItemId) -> Vec<ItemId> {
    (0..).map_while(|i| cx.tree.child_at(it, i)).collect()
}

fn visible(cx: &Cx, it: ItemId) -> bool {
    cx.tree.get(it).is_some_and(|n| n.visible)
}

fn is_rect(cx: &Cx, it: ItemId) -> bool {
    cx.tree.get(it).is_some_and(|n| matches!(n.kind, Kind::Rectangle(_)))
}

/// The leftmost and rightmost edges the label under `it` reaches: its texts and pictures.
/// (DIL's counted Rectangles too until 2026-12-09, when the Material press ripple -- a
/// circle the button clips -- made its narrow-button case fail; changed on both sides.)
fn reach(cx: &Cx, it: ItemId, right: &mut f32, left: &mut f32) {
    for k in kids(cx, it) {
        if !visible(cx, k) {
            continue;
        }
        let drawn = cx.tree.text(k).is_some() || cx.tree.image(k).is_some();
        let f = cx.tree.frame(k);
        if drawn && f.w > 0.0 && f.h > 0.0 {
            *right = right.max(f.x + f.w);
            *left = left.min(f.x);
        }
        reach(cx, k, right, left);
    }
}

fn shown(cx: &Cx, it: Option<ItemId>) -> bool {
    let Some(it) = it else { return false };
    let mut at = Some(it);
    while let Some(i) = at {
        if !visible(cx, i) {
            return false;
        }
        at = cx.tree.get(i).and_then(|n| n.parent);
    }
    let f = cx.tree.frame(it);
    f.w > 0.0 && f.h > 0.0
}

/// Whether any Text under `it` was cut short when last laid out.
fn any_truncated(cx: &Cx, it: ItemId) -> bool {
    kids(cx, it).into_iter().filter(|&k| visible(cx, k)).any(|k| cx.tree.text(k).is_some_and(|t| t.truncated()) || any_truncated(cx, k))
}

// the Button: IconLabel elides the text to the content width, so nothing is drawn past
// the button's edges.
rdil_test!(ControlsPass6, narrow_button_label_stays_inside, {
    let mut s = screen();
    let b = s.rect("#nb");
    let it = s.find("#nb").item();
    let (mut right, mut left) = (-1e9f32, 1e9f32);
    if let Some(it) = it {
        reach(s.cx(), it, &mut right, &mut left);
    }
    expect2!(right <= b.x + b.w + 0.5 && left >= b.x - 0.5, format!("the label stays inside the button {}; drawn from x {left} to {right}", rs(b)));
});

rdil_test!(ControlsPass6, narrow_check_box_label_stays_inside, {
    let mut s = screen();
    let b = s.rect("#ncb");
    let it = s.find("#ncb").item();
    let (mut right, mut left) = (-1e9f32, 1e9f32);
    if let Some(it) = it {
        reach(s.cx(), it, &mut right, &mut left);
    }
    expect2!(right <= b.x + b.w + 0.5, format!("the label stays inside the check box {}; drawn to x {right}", rs(b)));
});

// GroupBox: `label:` replaces the title item and is shown whatever `title` is.
rdil_test!(ControlsPass6, group_box_custom_label_shown, {
    let mut s = screen();
    let it = s.find("#gbc").item();
    let r = s.rect("#gbc");
    expect2!(shown(s.cx(), it), format!("the label CheckBox is shown, at {}", rs(r)));
});

// a click sets `checked` from C++, which leaves a binding on it in place.
rdil_test!(ControlsPass6, check_box_binding_survives_a_tap, {
    let mut s = screen();
    s.tap("#bcb");
    settles(&mut s, "the tap settles");
    expect2!(s.bcb_on(), "the tap checked it");
    call(&mut s, |k, cx, c, up| k.fn_flag_on(cx, c, up));
    settles(&mut s, "flag on settles");
    call(&mut s, |k, cx, c, up| k.fn_flag_off(cx, c, up));
    settles(&mut s, "flag off settles");
    expect2!(!s.bcb_on(), "the box follows root.flag back to off");
});

// MenuItem is the button: unchecked by the app, the next pick checks it.
rdil_test!(ControlsPass6, menu_item_unchecked_by_app_checks_on_next_pick, {
    let mut s = screen();
    call(&mut s, |k, cx, c, up| k.fn_mm_open(cx, c, up));
    settles(&mut s, "the menu opens");
    s.tap("#mi");
    settles(&mut s, "the pick settles");
    expect2!(s.mi_on(), "the first pick checked it");
    call(&mut s, |k, cx, c, up| k.fn_mi_off(cx, c, up));
    settles(&mut s, "the app's uncheck settles");
    expect2!(!s.mi_on(), "the app unchecked it");
    call(&mut s, |k, cx, c, up| k.fn_mm_open(cx, c, up));
    settles(&mut s, "the menu opens again");
    s.tap("#mi");
    settles(&mut s, "the second pick settles");
    expect2!(s.mi_on(), "the second pick checked it again");
});

// ComboBox::setModel: a new model puts currentIndex at 0 (or -1 empty).
rdil_test!(ControlsPass6, combo_box_new_model_resets_index, {
    let mut s = screen();
    call(&mut s, |k, cx, c, up| k.fn_cmb_to2(cx, c, up));
    settles(&mut s, "the index settles");
    expect_compare!(s.cmb_idx(), 2);
    call(&mut s, |k, cx, c, up| k.fn_cities_short(cx, c, up));
    settles(&mut s, "the model settles");
    expect2!(s.cmb_idx() == 0 && s.cmb_text() == "Coimbra", format!("index 0, 'Coimbra' shown; got {} '{}'", s.cmb_idx(), s.cmb_text()));
});

// the MenuBar takes Menus: each shows as an entry named by its title.
rdil_test!(ControlsPass6, menu_bar_shows_menu_titles, {
    let mut s = screen();
    let bar = s.rect("#mbar");
    expect2!(bar.h > 0.0, format!("the bar has a height, got {}", rs(bar)));
    expect2!(s.find("text:'File'").item().is_some(), "an entry 'File' is on the bar");
});

// a popup closing gives the focus back, so typing goes on into the field.
rdil_test!(ControlsPass6, menu_gives_focus_back_on_close, {
    let mut s = screen();
    call(&mut s, |k, cx, c, up| k.fn_tfm_focus_it(cx, c, up));
    s.frames(5);
    expect2!(s.tfm_focus(), "the field has focus");
    call(&mut s, |k, cx, c, up| k.fn_tf_menu_open(cx, c, up));
    s.frames(20);
    s.tap("#tfPaste");
    s.frames(20);
    expect2!(s.tfm_focus(), "the field has the focus back after the menu closed");
});

// SpinBox::setValue and Slider::setValue bound the value to the range.
rdil_test!(ControlsPass6, out_of_range_values_are_bounded, {
    let s = screen();
    expect_compare!(s.spo_val(), 10);
    expect2!(s.slo_val() == 1.0, format!("the slider's value is 1, got {}", s.slo_val()));
});

// CheckDelegate: the label is elided, the box stays inside the row.
rdil_test!(ControlsPass6, narrow_check_delegate_keeps_its_box, {
    let mut s = screen();
    // The text and the box (the 18-24 dp square); the ink circle round the box reaches past
    // the row, and is left out.
    let b = s.rect("#ncd");
    let it = s.find("#ncd").item();
    let cx = s.cx();
    let mut right = -1e9f32;
    let mut todo: Vec<ItemId> = it.into_iter().collect();
    while let Some(i) = todo.pop() {
        for k in kids(cx, i) {
            if !visible(cx, k) {
                continue;
            }
            let f = cx.tree.frame(k);
            let square = is_rect(cx, k) && f.w >= 16.0 && f.w <= 26.0 && f.w == f.h;
            if cx.tree.text(k).is_some() || square {
                right = right.max(f.x + f.w);
            }
            todo.push(k);
        }
    }
    expect2!(right <= b.x + b.w + 0.5, format!("everything stays inside the row {}; drawn to x {right}", rs(b)));
});

// ---- after the fixes: the APIs added ----

// the editable ComboBox: Return on text that matches a row (ignoring case) makes it
// current, and says accepted.
rdil_test!(ControlsPass6, editable_combo_box_accepts_a_typed_row, {
    let mut s = screen();
    expect2!(s.cme_edit() == "Lisbon", "editText starts as the current row's");
    let r = s.rect("#cme");
    s.tap_at(r.x + 30.0, r.y + r.h * 0.5);
    s.frames(10);
    s.key(Key_End, 0, "");
    for _ in 0..6 {
        s.key(Key_Backspace, 0, "");
    }
    s.type_text("porto");
    s.key(Key_Return, 0, "");
    s.frames(10);
    expect_compare!(s.cme_idx(), 1);
    expect_compare!(s.cme_accepted(), 1);
});

rdil_test!(ControlsPass6, page_footer_tab_bar_and_title, {
    let s = screen();
    expect_compare!(s.ftab_pos(), 1);
    expect2!(s.pgf_title() == "Inbox", "Page.title reads back");
});

rdil_test!(ControlsPass6, tool_tip_show_default_timeout_and_attached_show, {
    let mut s = screen();
    call(&mut s, |k, cx, c, up| k.fn_tip_say(cx, c, up));
    s.frames(5);
    expect2!(s.tipi_up() && s.tipi_text() == "Saved", "tip.show(\"Saved\") is up with its text");
    s.tap("#tipb");
    s.frames(5);
    expect2!(s.shared_up() && s.shared_text() == "Copied", format!("ToolTip.show(\"Copied\", 5000) shows the shared tip; up {}, text '{}'", s.shared_up(), s.shared_text()));
});

rdil_test!(ControlsPass6, text_area_append_slider_api_range_moves, {
    let mut s = screen();
    call(&mut s, |k, cx, c, up| k.fn_tap_log(cx, c, up));
    s.frames(5);
    expect2!(s.tap_text() == "one\ntwo", format!("append() adds paragraphs, got '{}'", s.tap_text()));
    expect2!(s.slv_vertical(), "orientation: Dil.Vertical makes it vertical");
    call(&mut s, |k, cx, c, up| k.fn_slv_up(cx, c, up));
    s.frames(5);
    expect2!((s.slv_val() - 0.1).abs() < 1e-6, format!("increase() steps by 0.1, got {}", s.slv_val()));
    call(&mut s, |k, cx, c, up| k.fn_spo_narrow(cx, c, up));
    s.frames(5);
    expect_compare!(s.spo_val(), 5);
});

rdil_test!(ControlsPass6, checkable_item_delegate, {
    let mut s = screen();
    s.tap("#idc");
    settles(&mut s, "the tap settles");
    expect2!(s.idc_on(), "a tap checks a checkable ItemDelegate");
});

// A content-sized Button is as wide as its label: snapping its frame to the device pixels
// of a fractional density must not cut the label. The narrow one is still cut.
rdil_test!(ControlsPass6, content_sized_buttons_never_cut_their_label, {
    for k in [1.0f32, 1.25, 1.5, 1.75, 2.0, 2.625, 3.0] {
        let mut s: S = Screen::with(opts(k));
        expect2!(s.settle(2000), "the screen settles");
        for id in ["#cs1", "#cs2", "#cs3"] {
            let it = s.find(id).item();
            let cut = it.is_some_and(|i| any_truncated(s.cx(), i));
            expect2!(!cut, format!("{id} is not cut at scale {k}"));
        }
        let nb = s.find("#nb").item();
        let cut = nb.is_some_and(|i| any_truncated(s.cx(), i));
        expect2!(cut, format!("the narrow button is cut at scale {k}"));
    }
});

// ApplicationWindow::setFooter makes a footer ToolBar's position Footer: with a 24 dp
// status bar and a 48 dp navigation bar, its content sits above the navigation bar.
rdil_test!(ControlsPass6E2e, footer_tool_bar_pads_the_bottom, {
    let mut s: Screen<ControlsProbe1007E2e> = Screen::with(ScreenOptions { width: 400.0, height: 800.0, scale: 1.0, ..Default::default() });
    rdil_ui::screen::set_insets(s.cx(), 0.0, 24.0, 0.0, 48.0);
    expect2!(s.settle(2000), "the screen settles");
    expect_compare!(s.fbar_pos(), 1);
    expect2!(s.fbar_safe_bottom() == 48.0 && s.fbar_safe_top() == 0.0, format!("safeBottom 48, safeTop 0; got {}, {}", s.fbar_safe_bottom(), s.fbar_safe_top()));
    let lab = s.rect("#flab");
    expect2!(lab.y + lab.h <= 800.0 - 48.0 + 0.5, format!("the footer's label is above the navigation bar, got {}", rs(lab)));
});

rdil_test_main!();
