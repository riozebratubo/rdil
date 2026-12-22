//! Controls review PASS 7 (2026-10-07): DIL's tests/regress/controls-1007b/controls_1007b_dtest.cpp
//! against screens/controls-1007b-probe.dil. Each check states the expected behaviour.

use rdil_test::screen::{Screen, ScreenOptions};
use rdil_test::{expect2, expect_compare, rdil_test, rdil_test_main};
use rdil_test_controls::style::controls_1007b_probe::ControlsProbe1007b;
use rdil_ui::generated::{Elide, NoUp, Wrap};
use rdil_ui::keys::*;
use rdil_ui::{Ctx, Cx, ItemId, Rect};

type P = ControlsProbe1007b;
type S = Screen<P>;

fn screen() -> S {
    let mut s: S = Screen::with(ScreenOptions { width: 420.0, height: 900.0, scale: 1.0, ..Default::default() });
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

/// Every visible Text under `it`, depth first.
fn texts(cx: &Cx, it: ItemId, out: &mut Vec<ItemId>) {
    for k in (0..).map_while(|i| cx.tree.child_at(it, i)) {
        if !cx.tree.get(k).is_some_and(|n| n.visible) {
            continue;
        }
        if cx.tree.text(k).is_some() {
            out.push(k);
        }
        texts(cx, k, out);
    }
}

// the Dialog header elides its title to the card: nothing of it is painted past the card's
// edge. A Text with neither wrap nor elide is painted at its natural width.
rdil_test!(ControlsPass7, dialog_long_title_stays_on_the_card, {
    let mut s = screen();
    call(&mut s, |k, cx, c, up| k.fn_dlg_open(cx, c, up));
    s.frames(20);
    expect2!(s.dlg_up(), "the dialog is up");
    let card = s.rect("#dlg");
    expect2!(card.w > 0.0, format!("the dialog has a frame, got {}", rs(card)));
    let dlg = s.find("#dlg").item();
    let (mut worst, mut worst_natural, mut worst_frame) = (-1e9f32, 0.0f32, 0.0f32);
    s.call_with(|_, cx, c| {
        let mut all = Vec::new();
        if let Some(d) = dlg {
            texts(cx, d, &mut all);
        }
        for t in all {
            let nat = cx.tree.implicit_size(t, c);
            let f = cx.tree.frame(t);
            // Only a Text with neither wrap nor elide is painted at its natural width.
            let free = cx.tree.text(t).is_some_and(|x| x.wrap_mode == Wrap::None && !x.wrap && x.elide == Elide::None);
            let right = f.x + if free { f.w.max(nat.w) } else { f.w };
            if right > worst {
                (worst, worst_natural, worst_frame) = (right, nat.w, f.w);
            }
        }
    });
    expect2!(worst <= card.x + card.w + 0.5, format!("every text stays on the card {}; one is painted to x {worst} (natural {worst_natural}, frame {worst_frame})", rs(card)));
});

// TabBar is a Container: an emptied bar ends at -1, and the first tab added to an
// empty bar becomes current (0).
rdil_test!(ControlsPass7, tab_bar_emptied_and_refilled_resets_index, {
    let mut s = screen();
    expect_compare!(s.tbe_count(), 3);
    call(&mut s, |k, cx, c, up| k.fn_tbe_to2(cx, c, up));
    settles(&mut s, "the index settles");
    expect_compare!(s.tbe_idx(), 2);
    call(&mut s, |k, cx, c, up| k.fn_tbe_empty(cx, c, up));
    settles(&mut s, "the emptied bar settles");
    expect_compare!(s.tbe_count(), 0);
    expect2!(s.tbe_idx() == -1, format!("an emptied bar has no current tab (expected: -1); got {}", s.tbe_idx()));
    call(&mut s, |k, cx, c, up| k.fn_tbe_refill(cx, c, up));
    settles(&mut s, "the refilled bar settles");
    expect_compare!(s.tbe_count(), 3);
    expect2!(s.tbe_idx() == 0, format!("the first tab added to an empty bar is current (expected: 0); got {}", s.tbe_idx()));
});

// ToolTip.show(text, 0): only a timeout > 0 starts the hide timer.
rdil_test!(ControlsPass7, tool_tip_shown_with_timeout_zero_stays, {
    let mut s = screen();
    call(&mut s, |k, cx, c, up| k.fn_tip_show0(cx, c, up));
    s.frames(10);
    expect2!(s.tip0_up(), "the tip is up");
    s.frames(120); // two seconds' worth of frames
    expect2!(s.tip0_up(), "the tip is still up after the frames");
});

// SpinBox.wrap: a step past `to` comes back in at `from`, and the ends never grey out.
rdil_test!(ControlsPass7, spin_box_wraps, {
    let mut s = screen();
    expect_compare!(s.sw_val(), 59);
    expect2!(s.sw_up_on(), "up stays enabled at the top when it wraps");
    call(&mut s, |k, cx, c, up| k.fn_sw_up(cx, c, up));
    settles(&mut s, "the step settles");
    expect_compare!(s.sw_val(), 0);
});

// the Switch: the thumb follows a horizontal drag; a wiggle short of halfway changes nothing.
rdil_test!(ControlsPass7, switch_thumb_drags, {
    let mut s = screen();
    let r = s.rect("#swd");
    let y = r.y + r.h * 0.5;
    s.press(0, r.x + 4.0, y);
    for x in [r.x + 14.0, r.x + 30.0, r.x + r.w + 30.0] {
        s.pointer_move(0, x, y);
    }
    s.release(0, r.x + r.w + 30.0, y);
    s.frames(20); // the settle animation
    expect2!(s.swd_on(), "dragged the whole way over, it is on");
    expect2!(s.swd_pos() > 0.99, format!("the thumb sits at the end, at {}", s.swd_pos()));
    s.press(0, r.x + r.w - 4.0, y);
    s.pointer_move(0, r.x + r.w - 12.0, y);
    s.release(0, r.x + r.w - 12.0, y);
    s.frames(20);
    expect2!(s.swd_on(), "a wiggle short of halfway leaves it on");
    expect2!(s.swd_pos() > 0.99, format!("the thumb went back, at {}", s.swd_pos()));
});

// the mnemonic label strips only the first &: "A&B&C" shows "AB&C".
rdil_test!(ControlsPass7, mnemonic_strips_first_only, {
    let mut s = screen();
    expect2!(s.find("text:'AB&C'").item().is_some(), "the label shows AB&C");
});

// the Tumbler shows five rows unless told otherwise.
rdil_test!(ControlsPass7, tumbler_default_rows, {
    let s = screen();
    expect_compare!(s.tum_vic(), 5);
});

// it holds a button pressed while Space is down on it, and the release clicks it once.
rdil_test!(ControlsPass7, space_holds_the_button_down, {
    let mut s = screen();
    call(&mut s, |k, cx, c, up| k.fn_spb_focus(cx, c, up));
    s.frames(3);
    s.key_down(Key_Space, 0, " ");
    s.frames(3);
    expect2!(s.spb_down(), "the button is down while Space is held");
    s.key_up(Key_Space, 0, " ");
    s.frames(3);
    expect2!(!s.spb_down(), "the button is up again");
    expect_compare!(s.spb_clicks(), 1);
});

// the autoRepeat runs for a held Space as it does for a held finger.
rdil_test!(ControlsPass7, space_autorepeats, {
    let mut s = screen();
    call(&mut s, |k, cx, c, up| k.fn_spr_focus(cx, c, up));
    s.frames(3);
    s.key_down(Key_Space, 0, " ");
    s.frames(30); // ~480 ms: past the 100 ms delay and a few 50 ms repeats
    s.key_up(Key_Space, 0, " ");
    s.frames(3);
    expect2!(s.spr_clicks() >= 2, format!("the repeat clicked while Space was held; got {}", s.spr_clicks()));
});

// the Dial with a stepSize: NoSnap (the default) takes the value where the finger points,
// SnapAlways snaps it to a step.
rdil_test!(ControlsPass7, dial_honours_snap_mode, {
    let mut s = screen();
    // the touch Dial: a tap turns nothing; a drag past the threshold does. From inside the
    // ring out to the left edge, on the centre line: 1/6 of the way round.
    let mut turn = |s: &mut S, sel: &str| {
        let n = s.rect(sel);
        s.press(1, n.x + n.w * 0.3, n.y + n.h * 0.5);
        s.pointer_move(1, n.x + 1.0, n.y + n.h * 0.5);
        s.release(1, n.x + 1.0, n.y + n.h * 0.5);
        expect2!(s.settle(2000), "the drag settles");
    };
    turn(&mut s, "#dns");
    let nv = s.dns_val();
    expect2!(nv > 10.0 && nv < 25.0 && (nv - 10.0 * (nv / 10.0 + 0.5).floor()).abs() > 0.5, format!("NoSnap leaves the value off the steps; got {nv}"));
    turn(&mut s, "#das");
    let av = s.das_val();
    expect2!((av - 20.0).abs() < 0.001, format!("SnapAlways lands on a step (20); got {av}"));
});

// AbstractButton: pressAndHold is said when someone listens, and the press is then no
// click -- the box stays unchecked.
rdil_test!(ControlsPass7, check_box_press_and_hold, {
    let mut s = screen();
    let r = s.rect("#chb");
    s.press(0, r.x + r.w * 0.5, r.y + r.h * 0.5);
    s.frames(70); // past the hold time
    s.release(0, r.x + r.w * 0.5, r.y + r.h * 0.5);
    s.frames(3);
    expect_compare!(s.chb_holds(), 1);
    expect2!(!s.chb_on(), "the held press did not toggle the box");
    expect_compare!(s.chb_clicks(), 0);
});

rdil_test_main!();
