//! The controls reviews of 2026-10-02 (DIL's tests/regress/controls-1002: controls_fixes,
//! controls_fixes2 and controls_pass3_probe), against screens/controls-fixes-test.dil,
//! controls-fixes2-test.dil and controls-pass3-probe.dil. Each check held a fix in place
//! that failed before it.

use rdil_test::screen::{Screen, ScreenOptions};
use rdil_test::{expect2, expect_compare, rdil_test, rdil_test_main};
use rdil_test_controls::style::controls_fixes2_test::ControlsFixes2Test;
use rdil_test_controls::style::controls_fixes_test::ControlsFixesTest;
use rdil_test_controls::style::controls_pass3_probe::ControlsPass3Probe;
use rdil_ui::generated::NoUp;
use rdil_ui::keys::*;
use rdil_ui::{Component, Ctx, Cx, ItemId, Rect};

fn screen<T: Component>() -> Screen<T> {
    // px == dp: the drives below speak frame coordinates
    Screen::with(ScreenOptions { width: 420.0, height: 900.0, scale: 1.0, ..Default::default() })
}

fn near(got: f32, want: f32, what: &str, tol: f32) {
    expect2!((got - want).abs() <= tol, format!("{what} (got {got}, want {want})"));
}

fn cx_(r: Rect) -> f32 {
    r.x + r.w * 0.5
}

fn cy_(r: Rect) -> f32 {
    r.y + r.h * 0.5
}

fn call<T: Component>(s: &mut Screen<T>, f: fn(&mut T, &mut Cx, &Ctx, &mut NoUp)) {
    s.call_with(|k, cx, c| f(k, cx, c, &mut NoUp));
}

fn settles<T: Component>(s: &mut Screen<T>, what: &str) {
    expect2!(s.settle(2000), what);
}

fn key<T: Component>(s: &mut Screen<T>, k: i32) {
    s.key(k, 0, "");
}

// ---- controls_fixes: Tumbler, RangeSlider, Slider, SpinBox, Button, SwipeDelegate,
// MessageDialog ----

type F1 = Screen<ControlsFixesTest>;

// A spin reports its row, and the current row rests in the middle.
rdil_test!(ControlsFixes, tumbler_reports_and_centres, {
    let mut s: F1 = screen();
    settles(&mut s, "the screen settles");
    expect_compare!(s.tumbler_index(), 2);
    // The view's first poll reports the starting row, so the watcher has fired once.
    expect_compare!(s.tumbler_picked(), 2);
    let window = s.rect("#tum");
    near(cy_(s.rect("text:'two'")), cy_(window), "the current row rests in the middle", 2.0);
    // One flick up: SnapOneItem moves one row on, and the control says so.
    s.swipe_at(cx_(window), cy_(window), 0.0, -40.0, 250);
    settles(&mut s, "the spin settles");
    expect_compare!(s.tumbler_index(), 3);
    expect_compare!(s.tumbler_picked(), 3);
    near(cy_(s.rect("text:'three'")), cy_(window), "the picked row rests in the middle", 2.0);
});

// Two handles parked together at `from` can be pulled apart again.
rdil_test!(ControlsFixes, range_slider_parked_pair_comes_apart, {
    let mut s: F1 = screen();
    settles(&mut s, "the screen settles");
    let r = s.rect("#band");
    s.press(1, cx_(r), cy_(r)); // midway: beyond both, the second's
    s.pointer_move(1, r.x + r.w * 0.8, cy_(r));
    s.release(1, r.x + r.w * 0.8, cy_(r));
    settles(&mut s, "the drag settles");
    near(s.band_lo() as f32, 0.0, "the first handle stayed at from", 0.5);
    expect2!(s.band_hi() > 50.0, format!("the second handle came away (got {})", s.band_hi()));
});

/// the touch slider (pass 15): the press moves nothing; the finger goes past the drag
/// threshold (8 dp) along the slider first. What it holds then.
fn slide_to<T: Component>(s: &mut Screen<T>, r: Rect) -> f32 {
    let at = r.x + r.w * 0.47;
    s.press(1, at - 14.0, cy_(r));
    s.pointer_move(1, at - 7.0, cy_(r));
    s.pointer_move(1, at, cy_(r));
    at
}

fn off_step(v: f64) -> bool {
    (v - 10.0 * (v / 10.0 + 0.5).floor()).abs() > 0.5
}

// the snapMode: NoSnap never snaps -- not even as the finger lets go.
rdil_test!(ControlsFixes, slider_no_snap_keeps_the_release_value, {
    let mut s: F1 = screen();
    settles(&mut s, "the screen settles");
    let r = s.rect("#slNo");
    let at = slide_to(&mut s, r);
    let held = s.no_snap_value();
    expect2!(off_step(held), format!("the drag landed off a step (got {held})"));
    s.release(1, at, cy_(r));
    settles(&mut s, "the release settles");
    near(s.no_snap_value() as f32, held as f32, "NoSnap left the value where the finger did", 0.01);
});

// ...and SnapOnRelease moves freely, then settles on a step.
rdil_test!(ControlsFixes, slider_snap_on_release_snaps_then, {
    let mut s: F1 = screen();
    settles(&mut s, "the screen settles");
    let r = s.rect("#slRel");
    let at = slide_to(&mut s, r);
    let held = s.rel_value();
    expect2!(off_step(held), format!("the drag is free of the steps (got {held})"));
    s.release(1, at, cy_(r));
    settles(&mut s, "the release settles");
    near(s.rel_value() as f32, (10.0 * (held / 10.0 + 0.5).floor()) as f32, "SnapOnRelease settled on the nearest step", 0.01);
});

// live: false: the handle follows the finger, the value waits for the release.
rdil_test!(ControlsFixes, slider_live_off_sets_value_on_release, {
    let mut s: F1 = screen();
    settles(&mut s, "the screen settles");
    let r = s.rect("#slLive");
    s.press(1, r.x + r.w * 0.1, cy_(r));
    s.pointer_move(1, r.x + r.w * 0.6, cy_(r));
    near(s.live_value() as f32, 0.0, "the value waits while the finger is down", 0.01);
    expect2!(s.live_pos() > 0.4, format!("the handle follows the finger anyway (got {})", s.live_pos()));
    s.release(1, r.x + r.w * 0.6, cy_(r));
    settles(&mut s, "the release settles");
    expect2!(s.live_value() > 40.0, format!("letting go set the value (got {})", s.live_value()));
});

fn first_editor(cx: &Cx, it: Option<ItemId>) -> Option<ItemId> {
    let it = it?;
    if cx.tree.text_input(it).is_some() {
        return Some(it);
    }
    (0..).map_while(|i| cx.tree.child_at(it, i)).find_map(|k| first_editor(cx, Some(k)))
}

// A typed number out of range is clamped into it, junk goes back to what was there, and
// the shown number keeps following step() after a typed edit.
rdil_test!(ControlsFixes, spin_box_clamps_and_keeps_showing, {
    let mut s: F1 = screen();
    settles(&mut s, "the screen settles");
    call(&mut s, |k, cx, c, up| k.fn_type_big(cx, c, up));
    expect_compare!(s.spin_value(), 200); // 999, clamped to `to`
    call(&mut s, |k, cx, c, up| k.fn_type_junk(cx, c, up));
    expect_compare!(s.spin_value(), 200); // not a number: left as it was
    call(&mut s, |k, cx, c, up| k.fn_bump_down(cx, c, up));
    expect_compare!(s.spin_value(), 199);
    let sp = s.find("#sp").item();
    let shown = first_editor(s.cx(), sp);
    expect2!(shown.is_some(), "the SpinBox holds a TextInput");
    if let Some(t) = shown {
        let text = s.cx().tree.text_input(t).map(|e| e.text().to_string()).unwrap_or_default();
        expect_compare!(text, "199");
    }
});

// An autoRepeat hold whose release lands off the button must not eat the next tap.
rdil_test!(ControlsFixes, auto_repeat_release_outside_eats_no_tap, {
    let mut s: F1 = screen();
    settles(&mut s, "the screen settles");
    let r = s.rect("#rep");
    s.press(1, cx_(r), cy_(r));
    s.advance(400); // past autoRepeatDelay: the repeat has said clicked
    expect2!(s.clicks() >= 1, format!("holding repeated (got {})", s.clicks()));
    s.pointer_move(1, cx_(r), r.y + r.h + 120.0);
    s.release(1, cx_(r), r.y + r.h + 120.0);
    settles(&mut s, "the hold settles");
    let before = s.clicks();
    s.tap_at(cx_(r), cy_(r));
    settles(&mut s, "the tap settles");
    expect_compare!(s.clicks(), before + 1);
});

// A SwipeDelegate given only swipe.right opens that way and no other.
rdil_test!(ControlsFixes, swipe_delegate_only_the_written_side, {
    let mut s: F1 = screen();
    settles(&mut s, "the screen settles");
    let r = s.rect("#sd");
    s.swipe_at(cx_(r), cy_(r), -160.0, 0.0, 250);
    settles(&mut s, "the swipe settles");
    near(s.row_pos() as f32, -1.0, "it opened to show swipe.right", 0.01);
    s.tap_at(cx_(r), cy_(r)); // a tap on an open row closes it
    settles(&mut s, "the close settles");
    near(s.row_pos() as f32, 0.0, "the tap closed it", 0.01);
    s.swipe_at(cx_(r), cy_(r), 160.0, 0.0, 250);
    settles(&mut s, "the other swipe settles");
    near(s.row_pos() as f32, 0.0, "no swipe.left, no move that way", 0.01);
});

// accept() called from a handler says accepted, once; a dismissal -- Back -- says rejected.
rdil_test!(ControlsFixes, message_dialog_accept_accepts, {
    let mut s: F1 = screen();
    settles(&mut s, "the screen settles");
    call(&mut s, |k, cx, c, up| k.fn_dlg_open(cx, c, up));
    s.frames(5);
    call(&mut s, |k, cx, c, up| k.fn_dlg_accept(cx, c, up));
    settles(&mut s, "the dialog settles");
    expect_compare!(s.dlg_accepted(), 1);
    expect_compare!(s.dlg_rejected(), 0);
    call(&mut s, |k, cx, c, up| k.fn_dlg_open(cx, c, up));
    s.frames(5);
    expect2!(s.back(), "Back lands on the open dialog");
    settles(&mut s, "the dismissal settles");
    expect_compare!(s.dlg_accepted(), 1);
    expect_compare!(s.dlg_rejected(), 1);
});

// A MessageDialog's buttons say the words the app gives them, as a Dialog's do.
rdil_test!(ControlsFixes, message_dialog_button_words, {
    let mut s: F1 = screen();
    settles(&mut s, "the screen settles");
    call(&mut s, |k, cx, c, up| k.fn_dlg_words_open(cx, c, up));
    settles(&mut s, "the dialog opens");
    expect_compare!(s.prop("#mdWords/dlg", "yesText"), "Sim");
    expect_compare!(s.prop("#mdWords/dlg", "noText"), "Não");
    expect_compare!(s.prop("#mdWords/dlg", "cancelText"), "Cancel");
});

// ---- controls_fixes2: Drawer, SplitView, TabBar, Menu, ComboBox, Dial, Slider ----

type F2 = Screen<ControlsFixes2Test>;

// A tap on the open drawer's panel does nothing; one on the dimmed part closes it.
rdil_test!(ControlsFixes2, drawer_panel_is_solid_to_a_tap, {
    let mut s: F2 = screen();
    settles(&mut s, "the screen settles");
    call(&mut s, |k, cx, c, up| k.fn_dr_open(cx, c, up));
    settles(&mut s, "the open settles");
    near(s.dr_pos() as f32, 1.0, "the drawer is in", 0.01);
    expect_compare!(s.dr_opened(), 1);
    s.tap_at(140.0, 450.0); // the middle of the 280 dp panel
    settles(&mut s, "the tap settles");
    near(s.dr_pos() as f32, 1.0, "a tap on the panel leaves it open", 0.01);
    expect_compare!(s.dr_closed(), 0);
    s.tap_at(360.0, 450.0); // the dimmed part beside it
    settles(&mut s, "the close settles");
    near(s.dr_pos() as f32, 0.0, "a tap on the scrim closes it", 0.01);
    expect_compare!(s.dr_closed(), 1);
});

// Letting a drag go slides the panel the rest of the way; it does not snap.
rdil_test!(ControlsFixes2, drawer_release_slides, {
    let mut s: F2 = screen();
    settles(&mut s, "the screen settles");
    call(&mut s, |k, cx, c, up| k.fn_dr_open(cx, c, up));
    settles(&mut s, "the open settles");
    // Drag the open panel's inner strip part-way out, slowly, and let go past halfway: it
    // belongs open, and slides back.
    s.press(1, 270.0, 450.0);
    for i in 1..=5 {
        s.pointer_move(1, 270.0 - 11.0 * i as f32, 450.0);
    }
    let mid_way = s.dr_pos() as f32;
    expect2!(mid_way < 0.999, format!("the drag moves the panel as it goes (got {mid_way})"));
    for i in 6..=10 {
        s.pointer_move(1, 270.0 - 11.0 * i as f32, 450.0);
    }
    s.release(1, 160.0, 450.0);
    let let_go = s.dr_pos() as f32;
    expect2!(let_go > 0.4 && let_go < 0.95, format!("the drag moved the panel (got {let_go})"));
    s.frames(2);
    let on_the_way = s.dr_pos() as f32;
    expect2!(on_the_way < 0.99, format!("the release slides rather than snaps (got {on_the_way})"));
    settles(&mut s, "the slide settles");
    near(s.dr_pos() as f32, 1.0, "it settled open", 0.01);
    // The wiggle said nothing: it was open before and open after.
    expect_compare!(s.dr_opened(), 1);
    expect_compare!(s.dr_closed(), 0);
    call(&mut s, |k, cx, c, up| k.fn_dr_close(cx, c, up));
    settles(&mut s, "the close settles");
    expect_compare!(s.dr_closed(), 1);
});

// A tap on the shut drawer's edge strip still lands on what is under it.
rdil_test!(ControlsFixes2, drawer_shut_edge_tap_lands_under, {
    let mut s: F2 = screen();
    settles(&mut s, "the screen settles");
    let r = s.rect("#edgeBtn");
    s.tap_at(8.0, cy_(r)); // inside the 20 dp strip, on the button
    settles(&mut s, "the tap settles");
    expect_compare!(s.edge_clicks(), 1);
});

// A vertical SplitView's handle follows the finger the whole way.
rdil_test!(ControlsFixes2, split_view_vertical_follows_the_finger, {
    let mut s: F2 = screen();
    settles(&mut s, "the screen settles");
    let a = s.rect("#paneA");
    near(a.h, 100.0, "the first pane starts where it asked", 2.0);
    let (hx, hy) = (cx_(a), a.y + a.h + 2.0); // on the handle under the pane
    s.press(1, hx, hy);
    for d in [20.0, 40.0, 60.0] {
        s.pointer_move(1, hx, hy + d);
    }
    s.release(1, hx, hy + 60.0);
    settles(&mut s, "the drag settles");
    near(s.rect("#paneA").h, 160.0, "the boundary came the whole 60", 2.0);
});

// Tabs added or taken away at run time are spread again, and an index past the end is
// clamped.
rdil_test!(ControlsFixes2, tab_bar_respreads_dynamic_tabs, {
    let mut s: F2 = screen();
    settles(&mut s, "the screen settles");
    expect_compare!(s.tab_count(), 2);
    call(&mut s, |k, cx, c, up| k.fn_more_tabs(cx, c, up));
    settles(&mut s, "the new tabs settle");
    expect_compare!(s.tab_count(), 4);
    let (bar, t3) = (s.rect("#bar"), s.rect("text:'t3'"));
    near(cx_(t3), bar.x + bar.w * 7.0 / 8.0, "the fourth tab takes its quarter", 3.0);
    call(&mut s, |k, cx, c, up| k.fn_pick_last(cx, c, up));
    settles(&mut s, "the pick settles");
    expect_compare!(s.tab_index(), 3);
    call(&mut s, |k, cx, c, up| k.fn_fewer_tabs(cx, c, up));
    settles(&mut s, "the fewer tabs settle");
    expect_compare!(s.tab_count(), 2);
    expect_compare!(s.tab_index(), 1); // clamped onto what is left
});

// The menu's keyboard: Down from nothing lands on the first row, walks on skipping the
// separator and the disabled row, wraps round the end, and Return picks.
rdil_test!(ControlsFixes2, menu_arrows_walk_and_return_picks, {
    let mut s: F2 = screen();
    settles(&mut s, "the screen settles");
    call(&mut s, |k, cx, c, up| k.fn_menu_open_now(cx, c, up));
    settles(&mut s, "the menu settles");
    expect2!(s.menu_open(), "the menu is open");
    expect_compare!(s.menu_index(), -1);
    key(&mut s, Key_Down);
    expect_compare!(s.menu_index(), 0);
    key(&mut s, Key_Down);
    expect_compare!(s.menu_index(), 3); // past the separator and the disabled row
    key(&mut s, Key_Down);
    expect_compare!(s.menu_index(), 0); // round the end
    key(&mut s, Key_Up);
    expect_compare!(s.menu_index(), 3);
    key(&mut s, Key_Return);
    settles(&mut s, "the pick settles");
    expect_compare!(s.menu_picked(), 3);
    expect2!(!s.menu_open(), "picking closed the menu");
    expect_compare!(s.menu_index(), -1);
    // Back closes it too, with nothing picked.
    call(&mut s, |k, cx, c, up| k.fn_menu_open_now(cx, c, up));
    settles(&mut s, "the menu settles again");
    expect2!(s.back(), "Back lands on the open menu");
    settles(&mut s, "the dismissal settles");
    expect2!(!s.menu_open(), "Back closed the menu");
});

// A combo box opened with currentIndex -1 highlights nothing; the arrows start at the
// first row; a second tap on the box closes the list.
rdil_test!(ControlsFixes2, combo_box_nothing_current_and_second_tap, {
    let mut s: F2 = screen();
    settles(&mut s, "the screen settles");
    let r = s.rect("#cb");
    s.tap_at(cx_(r), cy_(r));
    settles(&mut s, "the open settles");
    expect2!(s.combo_open(), "the list is open");
    expect_compare!(s.combo_hi(), -1);
    key(&mut s, Key_Down);
    expect_compare!(s.combo_hi(), 0);
    key(&mut s, Key_Return);
    settles(&mut s, "the pick settles");
    expect_compare!(s.combo_index(), 0);
    expect_compare!(s.combo_picks(), 1);
    expect2!(!s.combo_open(), "picking closed the list");
    s.tap_at(cx_(r), cy_(r));
    settles(&mut s, "the reopen settles");
    expect2!(s.combo_open(), "the list is open again");
    expect_compare!(s.combo_hi(), 0); // the current row, now there is one
    s.tap_at(cx_(r), cy_(r));
    settles(&mut s, "the second tap settles");
    expect2!(!s.combo_open(), "a second tap on the box closes the list");
    expect_compare!(s.combo_picks(), 1); // and picks nothing
});

// A drag across the dial's bottom gap is ignored; an ordinary drag still moves it.
rdil_test!(ControlsFixes2, dial_gap_does_not_jump, {
    let mut s: F2 = screen();
    settles(&mut s, "the screen settles");
    let r = s.rect("#di");
    near(r.w, 100.0, "the dial is its size", 1.0);
    let (ox, oy, rad) = (cx_(r), cy_(r), r.w * 0.4);
    // A point at `ang` degrees from the top: x = sin, y up = cos.
    let px = |ang: f32| ox + rad * ang.to_radians().sin();
    let py = |ang: f32| oy - rad * ang.to_radians().cos();
    // the travel, -140..140 (the dial-angles change; DIL's case was written for the old
    // -135..135 and was updated with this port): a value is (angle + 140) / 280.
    let at = |ang: f32| 100.0 * (ang + 140.0) / 280.0;
    // The arithmetic first, driven straight: (15, 70) in the dial's own dp is -120 degrees.
    call(&mut s, |k, cx, c, up| k.fn_dial_turn(cx, c, up));
    near(s.dial_value() as f32, at(-120.0), "turnTo lands where it points", 1.0);
    s.press(1, px(-120.0), py(-120.0));
    near(s.dial_value() as f32, at(-120.0), "the press lands where it points", 1.0);
    s.pointer_move(1, px(-60.0), py(-60.0));
    near(s.dial_value() as f32, at(-60.0), "an ordinary drag follows", 1.0);
    // A jump of more than half the range is ignored rather than slamming the value across
    // (the rule for a travel of 180 degrees or more; where a point in the gap itself goes
    // is dial_angles_test's).
    s.pointer_move(1, px(100.0), py(100.0));
    near(s.dial_value() as f32, at(-60.0), "the jump is ignored", 1.0);
    s.release(1, px(100.0), py(100.0));
    settles(&mut s, "the release settles");
    near(s.dial_value() as f32, at(-60.0), "letting go leaves it be", 1.0);
});

// A bare DragHandler under the test host, and one over a MouseArea that took the press.
rdil_test!(ControlsFixes2, drag_handler_probe, {
    let mut s: F2 = screen();
    settles(&mut s, "the screen settles");
    for (sel, steal) in [("#dragProbe", false), ("#stealProbe", true)] {
        let r = s.rect(sel);
        s.press(1, cx_(r), cy_(r));
        s.pointer_move(1, cx_(r) + 12.0, cy_(r));
        s.pointer_move(1, cx_(r) + 24.0, cy_(r));
        s.release(1, cx_(r) + 24.0, cy_(r));
        settles(&mut s, "the drag settles");
        if !steal {
            expect2!(s.dh_active() >= 1, format!("the handler took the drag (got {})", s.dh_active()));
            expect2!(s.dh_moved() >= 1, format!("it heard the translation (got {})", s.dh_moved()));
        } else {
            expect2!(s.block_presses() >= 1, format!("the area under it heard the press (got {})", s.block_presses()));
            expect2!(s.steal_active() >= 1, format!("the handler stole the drag (got {})", s.steal_active()));
        }
    }
});

// A grab taken away settles the slider as a release would: SnapOnRelease lands on a step.
rdil_test!(ControlsFixes2, slider_cancelled_grab_snaps, {
    let mut s: F2 = screen();
    settles(&mut s, "the screen settles");
    let r = s.rect("#slCan");
    slide_to(&mut s, r);
    let held = s.cn_value();
    expect2!(off_step(held), format!("the drag is free of the steps (got {held})"));
    // A press with the same id cancels the stale grab.
    s.press(1, 380.0, 700.0);
    s.release(1, 380.0, 700.0);
    settles(&mut s, "the cancel settles");
    near(s.cn_value() as f32, (10.0 * (held / 10.0 + 0.5).floor()) as f32, "the cancelled grab settled on the nearest step", 0.01);
});

// ---- controls_pass3_probe ----

type P3 = Screen<ControlsPass3Probe>;

// F1: a swipe row that closed ITSELF leaves the back key alone.
rdil_test!(ControlsPass3, swipe_self_close_leaves_back_alone, {
    let mut s: P3 = screen();
    settles(&mut s, "the screen settles");
    expect_compare!(s.stack_depth(), 1);
    call(&mut s, |k, cx, c, up| k.fn_push_detail(cx, c, up));
    settles(&mut s, "the push settles");
    expect_compare!(s.stack_depth(), 2);
    let r = s.rect("#sd");
    s.swipe_at(cx_(r), cy_(r), -160.0, 0.0, 250);
    settles(&mut s, "the swipe settles");
    near(s.row_pos() as f32, -1.0, "the row opened", 0.01);
    s.tap_at(cx_(r), cy_(r)); // a tap on an open row closes it
    settles(&mut s, "the close settles");
    near(s.row_pos() as f32, 0.0, "the tap closed it", 0.01);
    // The row is shut: Escape belongs to the page stack now.
    key(&mut s, Key_Escape);
    settles(&mut s, "the key settles");
    expect_compare!(s.stack_depth(), 1);
});

// opened() and closed() say the ends only.
rdil_test!(ControlsPass3, swipe_signals_say_the_ends_only, {
    let mut s: P3 = screen();
    settles(&mut s, "the screen settles");
    let r = s.rect("#sd");
    s.press(1, cx_(r), cy_(r));
    for i in 1..=10 {
        s.pointer_move(1, cx_(r) - 17.0 * i as f32, cy_(r));
    }
    s.release(1, cx_(r) - 170.0, cy_(r));
    s.frames(2);
    expect_compare!(s.sd_opened_n(), 0);
    settles(&mut s, "the open settles");
    near(s.row_pos() as f32, -1.0, "it opened", 0.01);
    expect_compare!(s.sd_opened_n(), 1);
    // A wiggle that ends where it began: open before, open after, nothing said.
    s.press(1, cx_(r), cy_(r));
    s.pointer_move(1, cx_(r) + 20.0, cy_(r));
    s.pointer_move(1, cx_(r) + 40.0, cy_(r));
    s.release(1, cx_(r) + 40.0, cy_(r));
    settles(&mut s, "the wiggle settles");
    near(s.row_pos() as f32, -1.0, "still open", 0.01);
    expect_compare!(s.sd_opened_n(), 1);
    expect_compare!(s.sd_closed_n(), 0);
    // The tap closes it: said once the slide has landed, not as it sets off.
    s.tap_at(cx_(r), cy_(r));
    s.frames(2);
    expect_compare!(s.sd_closed_n(), 0);
    settles(&mut s, "the close settles");
    near(s.row_pos() as f32, 0.0, "it closed", 0.01);
    expect_compare!(s.sd_closed_n(), 1);
});

// F2: a NON-modal drawer does not block input.
rdil_test!(ControlsPass3, non_modal_drawer_lets_the_press_through, {
    let mut s: P3 = screen();
    settles(&mut s, "the screen settles");
    call(&mut s, |k, cx, c, up| k.fn_dr_open(cx, c, up));
    settles(&mut s, "the open settles");
    near(s.dr_pos() as f32, 1.0, "the drawer is in", 0.01);
    let b = s.rect("#sideBtn");
    s.tap_at(cx_(b), cy_(b)); // outside the 200 dp panel, on the button
    settles(&mut s, "the tap settles");
    near(s.dr_pos() as f32, 0.0, "the press outside closed it", 0.01);
    expect_compare!(s.side_clicks(), 1);
});

// F3, cleared: a menu placed at a point sizes as an anchored one does.
rdil_test!(ControlsPass3, menu_at_a_point_sizes_like_an_anchored_one, {
    let mut s: P3 = screen();
    settles(&mut s, "the screen settles");
    call(&mut s, |k, cx, c, up| k.fn_menu_open(cx, c, up));
    settles(&mut s, "the open settles");
    expect2!(s.menu_up(), "the menu is up");
    let anchored = s.rect("#m").w;
    call(&mut s, |k, cx, c, up| k.fn_menu_close(cx, c, up));
    settles(&mut s, "the close settles");
    call(&mut s, |k, cx, c, up| k.fn_menu_point(cx, c, up));
    settles(&mut s, "the point open settles");
    expect2!(s.menu_up(), "the menu is up again");
    near(s.rect("#m").w, anchored, "one menu, one width, however it was opened", 1.0);
});

// A menu of thirty rows is cut to the screen, and the arrows scroll the rows.
rdil_test!(ControlsPass3, long_menu_scrolls_under_the_keys, {
    let mut s: P3 = screen();
    settles(&mut s, "the screen settles");
    call(&mut s, |k, cx, c, up| k.fn_long_open(cx, c, up));
    settles(&mut s, "the open settles");
    let menu = s.rect("#mLong");
    expect2!(menu.h <= 900.0, format!("it is cut to the screen (got {})", menu.h));
    // Walk to row 24 -- well past what the card can show -- and pick it.
    for _ in 0..25 {
        key(&mut s, Key_Down);
    }
    settles(&mut s, "the walk settles");
    key(&mut s, Key_Return);
    settles(&mut s, "the pick settles");
    expect_compare!(s.long_picked(), 24);
    // Again -- and this time a tap near the card's top lands on a later row.
    call(&mut s, |k, cx, c, up| k.fn_long_open(cx, c, up));
    settles(&mut s, "the second open settles");
    for _ in 0..25 {
        key(&mut s, Key_Down);
    }
    settles(&mut s, "the second walk settles");
    let again = s.rect("#mLong");
    s.tap_at(cx_(again), again.y + 30.0);
    settles(&mut s, "the tap settles");
    expect2!(s.long_picked() >= 5, format!("the top of the card shows a later row (picked {})", s.long_picked()));
});

// Up and Down turn the Dial, as the takes all four arrows.
rdil_test!(ControlsPass3, dial_takes_up_and_down, {
    let mut s: P3 = screen();
    settles(&mut s, "the screen settles");
    call(&mut s, |k, cx, c, up| k.fn_dial_focus(cx, c, up));
    settles(&mut s, "the focus settles");
    key(&mut s, Key_Up);
    settles(&mut s, "the key settles");
    near(s.dial_val() as f32, 60.0, "Up turned it up", 0.01);
    key(&mut s, Key_Down);
    settles(&mut s, "the key settles");
    near(s.dial_val() as f32, 50.0, "Down turned it down", 0.01);
});

// autoRepeat says released() for every repeat, as the buttons do.
rdil_test!(ControlsPass3, auto_repeat_says_released, {
    let mut s: P3 = screen();
    settles(&mut s, "the screen settles");
    let r = s.rect("#rbtn");
    s.press(1, cx_(r), cy_(r));
    s.frames(40); // well past the 50 ms delay and a few 50 ms repeats
    let (rel, clk) = (s.rep_released(), s.rep_clicked());
    expect2!(clk >= 1, format!("it repeated at all (clicked {clk})"));
    expect2!(rel >= 1, format!("each repeat said released() (got {rel})"));
    s.release(1, cx_(r), cy_(r));
    settles(&mut s, "the release settles");
});

// Hiding the middle pane leaves a handle between its visible neighbours.
rdil_test!(ControlsPass3, split_handle_spans_hidden_pane, {
    let mut s: P3 = screen();
    settles(&mut s, "the screen settles");
    near(s.a_w() as f32, 100.0, "the first pane starts where it asked", 2.0);
    call(&mut s, |k, cx, c, up| k.fn_hide_mid(cx, c, up));
    settles(&mut s, "the hide settles");
    near(s.a_w() as f32, 100.0, "the first pane keeps its room", 2.0);
    let sp = s.rect("#hsplit");
    let (hx, hy) = (sp.x + s.a_w() as f32 + 1.0, cy_(sp));
    s.press(1, hx, hy);
    s.pointer_move(1, hx + 20.0, hy);
    s.pointer_move(1, hx + 40.0, hy);
    s.release(1, hx + 40.0, hy);
    settles(&mut s, "the drag settles");
    near(s.a_w() as f32, 140.0, "the boundary followed the finger", 2.0);
});

// An interactive PageIndicator under a sliding finger: the release commits, once.
rdil_test!(ControlsPass3, page_indicator_slides_across_dots, {
    let mut s: P3 = screen();
    settles(&mut s, "the screen settles");
    let r = s.rect("#pi");
    let cell = r.w / 5.0;
    s.press(1, r.x + cell * 0.5, cy_(r));
    s.frames(1);
    expect_compare!(s.pi_last(), -1); // nothing committed by the press
    expect_compare!(s.pi_taps(), 0);
    for k in [1.5, 2.5, 3.5] {
        s.pointer_move(1, r.x + cell * k, cy_(r));
    }
    s.release(1, r.x + cell * 3.5, cy_(r));
    settles(&mut s, "the slide settles");
    expect_compare!(s.pi_last(), 3); // the release took the dot under it
    expect_compare!(s.pi_taps(), 1); // once, not one per dot crossed
});

rdil_test_main!();
