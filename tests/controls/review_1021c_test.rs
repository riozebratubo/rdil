//! Controls review PASS 20 (2026-10-21), the controls the earlier passes hardly read: DIL's
//! tests/regress/controls-1021c/controls_1021c_dtest.cpp against
//! screens/controls-1021c-probe.dil. The screen-reader case needs `--features a11y`.

use rdil_test::screen::{Screen, ScreenOptions};
use rdil_test::{expect2, rdil_test, rdil_test_main};
use rdil_test_controls::style::controls_1021c_probe::{ControlsProbe1021c, ControlsProbe1021cFix};
use rdil_ui::generated::NoUp;
use rdil_ui::item::Kind;
use rdil_ui::keys::*;
use rdil_ui::{Component, Ctx, Cx, ItemId, Tree};

fn screen<T: Component>() -> Screen<T> {
    let mut s: Screen<T> = Screen::with(ScreenOptions { width: 420.0, height: 700.0, scale: 1.0, dt: 1.0 / 60.0, ..Default::default() });
    expect2!(s.settle(2000), "the screen settles");
    s
}

fn call<T: Component>(s: &mut Screen<T>, f: fn(&mut T, &mut Cx, &Ctx, &mut NoUp)) {
    s.call_with(|k, cx, c| f(k, cx, c, &mut NoUp));
}

/// The first item under `it` (itself included) that `pick` takes.
fn first_in(t: &Tree, it: ItemId, pick: &dyn Fn(&Tree, ItemId) -> bool) -> Option<ItemId> {
    if pick(t, it) {
        return Some(it);
    }
    t.get(it)?.kids().iter().find_map(|&k| first_in(t, k, pick))
}

type P = ControlsProbe1021c;

rdil_test!(ControlsPass20, color_inputs_hex_keeps_alpha, {
    let mut s = screen::<P>();
    call(&mut s, |k, cx, c, up| k.fn_ci_type_hex(cx, c, up));
    s.frames(3);
    expect2!((s.ci_alpha() - 0.5).abs() < 0.01, format!("\"#ff0000\" typed into ColorInputs at alpha 0.5: alpha now {}; want 0.5", s.ci_alpha()));
});

rdil_test!(ControlsPass20, button_group_check_state_written_checks_all, {
    let mut s = screen::<P>();
    call(&mut s, |k, cx, c, up| k.fn_grp_all(cx, c, up));
    s.frames(3);
    expect2!(s.c1_on() && s.c2_on(), format!("grp.checkState = Dil.Checked: buttons {},{}; want both checked", s.c1_on(), s.c2_on()));
    call(&mut s, |k, cx, c, up| k.fn_grp_none(cx, c, up));
    s.frames(3);
    expect2!(!s.c1_on() && !s.c2_on(), format!("grp.checkState = Dil.Unchecked: buttons {},{}; want both unchecked", s.c1_on(), s.c2_on()));
});

rdil_test!(ControlsPass20, code_view_scroll_bar_inside_view, {
    let mut s = screen::<P>();
    let Some(cv) = s.find("#cv").item() else {
        expect2!(false, "the CodeView is found");
        return;
    };
    let t = &s.cx().tree;
    let flick = first_in(t, cv, &|t, i| t.flick_has_bar(i, true));
    expect2!(flick.is_some(), "CodeView has a vertical ScrollBar");
    let Some(f) = flick else { return };
    let frame = |i: ItemId| t.get(i).map(|n| n.frame).unwrap_or_default();
    let (cvf, ff) = (frame(cv), frame(f));
    let right = cvf.x + cvf.w;
    let bar = first_in(t, cv, &|t, i| matches!(t.get(i).map(|n| &n.kind), Some(Kind::ScrollBar(_))) && t.scroll_bar(i).is_some_and(|b| b.vertical()));
    let edge = bar.map_or(ff.x + ff.w, |b| frame(b).x + frame(b).w);
    expect2!(bar.is_some(), "CodeView's ScrollBar is written into the view (parent: control)");
    if let Some(b) = bar {
        let bf = frame(b);
        expect2!(bf.x >= cvf.x && bf.w > 0.0, format!("CodeView's ScrollBar at x {}, {} wide", bf.x, bf.w));
    }
    expect2!(edge <= right + 0.5, format!("CodeView's vertical ScrollBar rides the right edge of a list {} px wide, at x {edge}; the view ends at {right}", ff.w));
});

// ---- the fixes' own checks -----------------------------------------------------------

type Fix = ControlsProbe1021cFix;

rdil_test!(ControlsPass20Fix, select_all_parent_box_drives_group_both_ways, {
    let mut s = screen::<Fix>();
    let step = |s: &mut Screen<Fix>, sel: &str, want: (bool, bool, i32), what: &str| {
        s.tap(sel);
        s.settle(2000);
        expect2!(
            (s.k1_on(), s.k2_on(), s.parent_state()) == want,
            format!("{what}: children {},{}, parent state {}; want {want:?}", s.k1_on(), s.k2_on(), s.parent_state())
        );
    };
    step(&mut s, "text:'Parent'", (true, true, 2), "parent tapped");
    step(&mut s, "text:'Child two'", (true, false, 1), "child two unchecked");
    step(&mut s, "text:'Parent'", (true, true, 2), "partial parent tapped");
    step(&mut s, "text:'Parent'", (false, false, 0), "parent tapped again");
});

rdil_test!(ControlsPass20Fix, range_slider_tab_reaches_second_handle, {
    let mut s = screen::<Fix>();
    call(&mut s, |k, cx, c, up| k.fn_rs_focus(cx, c, up));
    s.frames(2);
    s.key(Key_Right, 0, "");
    s.frames(2);
    expect2!(s.rs_first() == 3.0 && s.rs_second() == 8.0, format!("Right on a focused RangeSlider 2..8: {}..{}; want 3..8", s.rs_first(), s.rs_second()));
    s.key(Key_Tab, 0, "");
    s.frames(2);
    expect2!(!s.after_focused(), "the first Tab stays in the RangeSlider (on its second handle)");
    s.key(Key_Right, 0, "");
    s.frames(2);
    expect2!(s.rs_first() == 3.0 && s.rs_second() == 9.0, format!("Tab, Right: {}..{}; want 3..9", s.rs_first(), s.rs_second()));
    s.key(Key_Backtab, 0, "");
    s.key(Key_Left, 0, "");
    s.frames(2);
    expect2!(s.rs_first() == 2.0 && s.rs_second() == 9.0, format!("Backtab, Left: {}..{}; want 2..9", s.rs_first(), s.rs_second()));
    s.key(Key_Tab, 0, "");
    s.key(Key_Tab, 0, "");
    s.frames(2);
    s.key(Key_Right, 0, "");
    s.frames(2);
    expect2!(s.after_focused(), format!("a second Tab leaves the RangeSlider for the CheckBox after it (then Right gave {}..{})", s.rs_first(), s.rs_second()));
});

rdil_test!(ControlsPass20Fix, picker_slider_key_steps_from_end, {
    let mut s = screen::<Fix>();
    call(&mut s, |k, cx, c, up| k.fn_ps_focus(cx, c, up));
    s.frames(2);
    s.key(Key_Left, 0, "");
    s.frames(2);
    expect2!((s.ps_pos() - 0.9).abs() < 0.001, format!("Left on a PickerSlider at 1: {}; want 0.9", s.ps_pos()));
});

rdil_test!(ControlsPass20Fix, code_view_overlapping_spans_draw_once, {
    let mut s = screen::<Fix>();
    let mut t = String::new();
    s.call_with(|k, cx, c| t = k.fn_cvp_text(cx, c, &mut NoUp));
    expect2!(t == "abcdef", format!("pieces of \"abcdef\" with spans 0+4, 2+3, 5+9 read \"{t}\""));
});

rdil_test!(ControlsPass20Fix, piano_no_octaves_and_hidden_alpha, {
    let mut s = screen::<Fix>();
    let mut n = 0;
    s.call_with(|k, cx, c| n = k.fn_pk_note(cx, c, &mut NoUp));
    expect2!(n == -1, format!("noteAt on a PianoKeyboard with no octaves: {n}; want -1"));
    call(&mut s, |k, cx, c, up| k.fn_ci9_type(cx, c, up));
    s.frames(2);
    expect2!((s.ci9_alpha() - 0.5).abs() < 0.01, format!("\"#ffff0000\" without showAlpha: alpha {}; want 0.5 (the alpha digits are not shown, so not read)", s.ci9_alpha()));
});

#[cfg(feature = "a11y")]
rdil_test!(ControlsPass20Fix, adjust_reaches_each_handle_and_axis, {
    use rdil_ui::a11y;
    use rdil_ui::popup::overlay::a11y_layers;
    let mut s = screen::<Fix>();
    let root = s.root();
    let adjust = |s: &mut Screen<Fix>, name: &str, dir: i32| {
        let mut took = false;
        s.call_with(|k, cx, c| {
            let layers = a11y_layers(cx, root);
            let Some(it) = a11y::tree(&cx.tree, root, &layers).iter().find(|n| n.name == name && n.adjustable).map(|n| n.item) else { return };
            let mut d = |cx: &mut Cx, f, a: &mut rdil_ui::Args| k.dil_fire_out(cx, c, f, a, &mut NoUp);
            took = a11y::adjust_item(cx, &mut d, c, root, &layers, it, dir);
        });
        s.frames(2);
        took
    };
    expect2!(adjust(&mut s, "Range end", 1) && s.rs_second() == 9.0 && s.rs_first() == 2.0, format!("adjust +1 on \"Range end\": {}..{}; want 2..9", s.rs_first(), s.rs_second()));
    expect2!(adjust(&mut s, "Range start", -1) && s.rs_first() == 1.0, format!("adjust -1 on \"Range start\": {}; want 1", s.rs_first()));
    expect2!(adjust(&mut s, "Lightness", 1) && (s.sl_l() - 0.6).abs() < 0.001 && (s.sl_s() - 0.5).abs() < 0.001, format!("adjust +1 on \"Lightness\": s {}, l {}; want 0.5, 0.6", s.sl_s(), s.sl_l()));
    expect2!(adjust(&mut s, "Saturation", -1) && (s.sl_s() - 0.4).abs() < 0.001, format!("adjust -1 on \"Saturation\": s {}; want 0.4", s.sl_s()));
    let cx = s.cx();
    let layers = a11y_layers(cx, root);
    expect2!(a11y::tree(&cx.tree, root, &layers).iter().any(|n| n.name == "Hex"), "the ColorInputs hex field is named \"Hex\"");
});

rdil_test_main!();
