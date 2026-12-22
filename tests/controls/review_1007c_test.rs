//! Controls review PASS 8 (2026-10-07): DIL's tests/regress/controls-1007c/controls_1007c_dtest.cpp
//! against screens/controls-1007c-probe.dil, and controls_1007c_matyou_dtest.cpp against
//! controls-1007c-matyou-probe.dil (Material You alone: `--no-default-features --features
//! materialyou,tolerant`).

use rdil_test::screen::{Screen, ScreenOptions};
use rdil_test::{expect2, expect_compare, rdil_test, rdil_test_main};
use rdil_test_controls::style::controls_1007c_probe::ControlsProbe1007c;
use rdil_ui::generated::NoUp;
use rdil_ui::{Ctx, Cx};

type P = ControlsProbe1007c;
type S = Screen<P>;

fn screen() -> S {
    let mut s: S = Screen::with(ScreenOptions { width: 420.0, height: 900.0, scale: 1.0, ..Default::default() });
    expect2!(s.settle(2000), "the screen settles");
    s
}

fn call(s: &mut S, f: fn(&mut P, &mut Cx, &Ctx, &mut NoUp)) {
    s.call_with(|k, cx, c| f(k, cx, c, &mut NoUp));
}

fn settles(s: &mut S, what: &str) {
    expect2!(s.settle(2000), what);
}

// the number model: Tumbler { model: 24 } is 24 rows, "0" to "23".
rdil_test!(ControlsPass8, tumbler_number_model, {
    let mut s = screen();
    expect_compare!(s.tnum_count(), 24);
    expect2!(s.tnum_text() == "0", format!("the first row is \"0\"; got \"{}\"", s.tnum_text()));
    expect2!(s.find("text:'23'").item().is_some(), "a row shows \"23\"");
});

// the Tumbler walks currentIndex with its values.
rdil_test!(ControlsPass8, tumbler_index_walks_with_the_model, {
    let mut s = screen();
    call(&mut s, |k, cx, c, up| k.fn_tw_to4(cx, c, up));
    settles(&mut s, "the index settles");
    expect_compare!(s.tw_idx(), 4);
    call(&mut s, |k, cx, c, up| k.fn_tw_empty(cx, c, up));
    settles(&mut s, "the emptied tumbler settles");
    expect2!(s.tw_idx() == -1, format!("an emptied tumbler has no current row (expected: -1); got {}", s.tw_idx()));
    call(&mut s, |k, cx, c, up| k.fn_tw_refill(cx, c, up));
    settles(&mut s, "the refilled tumbler settles");
    expect2!(s.tw_idx() == 0, format!("values coming to an empty tumbler start it at 0; got {}", s.tw_idx()));
});

// AbstractButton::click() does nothing while the control is disabled.
rdil_test!(ControlsPass8, disabled_click_is_a_noop, {
    let mut s = screen();
    call(&mut s, |k, cx, c, up| k.fn_db_click(cx, c, up));
    call(&mut s, |k, cx, c, up| k.fn_dcb_click(cx, c, up));
    settles(&mut s, "the calls settle");
    expect_compare!(s.db_clicks(), 0);
    expect2!(!s.dcb_on(), "the disabled box stays unchecked");
});

// released() on a CheckBox and a Switch; a quick second tap says doubleClicked().
rdil_test!(ControlsPass8, released_and_double_clicked, {
    let mut s = screen();
    let rc = s.rect("#rc");
    s.tap_at(rc.x + rc.w * 0.5, rc.y + rc.h * 0.5);
    s.frames(3);
    expect_compare!(s.rel_n(), 1);
    let sw = s.rect("#swr");
    s.tap_at(sw.x + sw.w * 0.5, sw.y + sw.h * 0.5);
    s.frames(3);
    expect_compare!(s.sw_rel(), 1);
    // Two quick taps: the second one is the double click.
    s.tap_at(rc.x + rc.w * 0.5, rc.y + rc.h * 0.5);
    s.frames(2);
    s.tap_at(rc.x + rc.w * 0.5, rc.y + rc.h * 0.5);
    s.frames(3);
    expect2!(s.dbl_n() >= 1, format!("two quick taps said doubleClicked; got {}", s.dbl_n()));
});

// DelayButton: with pressAndHold connected, a held press says it and is then no click.
rdil_test!(ControlsPass8, delay_button_press_and_hold, {
    let mut s = screen();
    let r = s.rect("#dhb");
    s.press(0, r.x + r.w * 0.5, r.y + r.h * 0.5);
    s.frames(90); // past the 200 ms delay and the 400 ms hold
    s.release(0, r.x + r.w * 0.5, r.y + r.h * 0.5);
    s.frames(5);
    expect_compare!(s.dhb_holds(), 1);
    expect_compare!(s.dhb_acts(), 1);
    expect_compare!(s.dhb_clicks(), 0);
    expect2!(!s.dhb_on(), "the held press did not check it (the wasHeld)");
});

// SpinBox up.pressed: whether the + indicator has the finger.
rdil_test!(ControlsPass8, spin_box_up_pressed, {
    let mut s = screen();
    expect2!(!s.sb_up_p(), "up is not pressed at rest");
    let r = s.rect("#sb");
    s.press(0, r.x + r.w - 8.0, r.y + r.h * 0.5);
    s.frames(3);
    expect2!(s.sb_up_p(), "up.pressed while the finger is on the + button");
    s.release(0, r.x + r.w - 8.0, r.y + r.h * 0.5);
    s.frames(3);
    expect2!(!s.sb_up_p(), "up is not pressed after the release");
});

// ItemDelegate autoExclusive keeps one of the pair checked, and the checked one stays.
rdil_test!(ControlsPass8, item_delegate_auto_exclusive, {
    let mut s = screen();
    expect2!(s.ida_on() && !s.idb_on(), "A starts checked");
    let b = s.rect("#idb");
    s.tap_at(b.x + b.w * 0.5, b.y + b.h * 0.5);
    settles(&mut s, "the tap settles");
    expect2!(s.idb_on(), "B is checked after its tap");
    expect2!(!s.ida_on(), "A came off: one of the set at a time");
    s.tap_at(b.x + b.w * 0.5, b.y + b.h * 0.5);
    settles(&mut s, "the second tap settles");
    expect2!(s.idb_on(), "the checked one of an exclusive set stays on");
});

// it gives a RangeSlider the same implicit length as a Slider.
rdil_test!(ControlsPass8, range_slider_implicit_width, {
    let s = screen();
    expect2!((s.rsi_w() - s.slider_len()).abs() < 0.5, format!("a bare RangeSlider is Theme.sliderLength ({}) wide; got {}", s.slider_len(), s.rsi_w()));
});

// ToolTip.show("") says nothing; DIL's own show(), with no words, keeps the ones it has.
rdil_test!(ControlsPass8, tool_tip_show_empty_clears, {
    let mut s = screen();
    call(&mut s, |k, cx, c, up| k.fn_tt_show(cx, c, up));
    s.frames(3);
    expect2!(s.tt_text() == "words", format!("show(\"words\") says them; got \"{}\"", s.tt_text()));
    call(&mut s, |k, cx, c, up| k.fn_tt_bare(cx, c, up));
    s.frames(3);
    expect2!(s.tt_text() == "words", format!("show() keeps the words it has; got \"{}\"", s.tt_text()));
    call(&mut s, |k, cx, c, up| k.fn_tt_clear(cx, c, up));
    s.frames(3);
    expect2!(s.tt_text().is_empty(), format!("show(\"\") says nothing; got \"{}\"", s.tt_text()));
});

// Material You: the switch's thumb follows a drag (its SwitchIndicator reads `position`
// while pressed).
#[cfg(all(feature = "materialyou", not(feature = "material"), not(feature = "simple"), not(feature = "fluent"), not(feature = "cupertino")))]
rdil_test!(ControlsPass8MatYou, switch_thumb_follows_the_drag, {
    use rdil_test_controls::style::controls_1007c_matyou_probe::ControlsProbe1007cM;
    use rdil_ui::ItemId;
    /// The thumb: the smallest visible square Rectangle under the switch.
    fn thumb_of(cx: &Cx, it: ItemId) -> Option<ItemId> {
        let mut best: Option<ItemId> = None;
        let w = |k: ItemId| cx.tree.frame(k).w;
        for k in (0..).map_while(|i| cx.tree.child_at(it, i)) {
            if !cx.tree.get(k).is_some_and(|n| n.visible) {
                continue;
            }
            let f = cx.tree.frame(k);
            let rect = cx.tree.get(k).is_some_and(|n| matches!(n.kind, rdil_ui::generated::Kind::Rectangle(_)));
            if rect && f.w > 4.0 && f.w <= 32.0 && f.h > 4.0 && f.w == f.h && best.is_none_or(|b| f.w < w(b)) {
                best = Some(k);
            }
            if let Some(d) = thumb_of(cx, k)
                && best.is_none_or(|b| w(d) < w(b))
            {
                best = Some(d);
            }
        }
        best
    }
    let mut s: Screen<ControlsProbe1007cM> = Screen::with(ScreenOptions { width: 420.0, height: 300.0, scale: 1.0, ..Default::default() });
    expect2!(s.settle(2000), "the screen settles");
    let thumb_cx = |s: &mut Screen<ControlsProbe1007cM>| {
        let it = s.find("#swm").item();
        let cx = s.cx();
        it.and_then(|i| thumb_of(cx, i)).map_or(-1.0, |t| {
            let f = cx.tree.frame(t);
            f.x + f.w * 0.5
        })
    };
    let r = s.rect("#swm");
    let y = r.y + r.h * 0.5;
    let c0 = thumb_cx(&mut s);
    expect2!(c0 > 0.0, "the thumb is found at rest");
    s.press(0, r.x + 4.0, y);
    s.pointer_move(0, r.x + 14.0, y); // past the slop, sideways
    s.pointer_move(0, r.x + r.w * 0.75, y); // three quarters over
    s.frames(3);
    expect2!(s.swm_pos() > 0.4, format!("the control's position follows, at {}", s.swm_pos()));
    let c1 = thumb_cx(&mut s);
    expect2!(c1 > c0 + 8.0, format!("the DRAWN thumb followed the finger mid-drag: centre {c0} -> {c1}"));
    s.release(0, r.x + r.w * 0.75, y);
    s.frames(40); // the spring
    expect2!(s.swm_on(), "let go past halfway, it is on");
    let c2 = thumb_cx(&mut s);
    expect2!(c2 >= c1 - 1.0, format!("the thumb settled at the on end: centre {c2}"));
});

rdil_test_main!();
