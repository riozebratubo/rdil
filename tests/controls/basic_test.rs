//! v10 stage 2's control screen (DIL's tests/controls-core/basic-test.cpp), against
//! screens/basic-test.dil: the checkables, the value controls, and what the rest show.
//! No window and no GL; scale 1, so a dp is a px; frames 16 ms apart.
//!
//!   .\tests\rdil-test.ps1 -Suites rdil-test-controls/basic_test

#[path = "support.rs"]
mod support;

use rdil_test::{rdil_test, rdil_test_main, verify2};
use rdil_test_controls::style::basic_test::BasicTest;
use rdil_test_controls::style::button_group::ButtonGroup;
use rdil_ui::reflect::Value;
use support::*;

fn near(got: f64, want: f64, slack: f64) -> bool {
    got >= want - slack && got <= want + slack
}

rdil_test!(BasicTest, checkables, {
    let mut s = screen::<BasicTest>(2000.0);
    s.frames(4);

    // CheckBox.
    verify2!(!flag(&mut s, "#box", "checked"), "a CheckBox starts off");
    let b = item(&mut s, "#box");
    tap_item(&mut s, b, 0.5, 0.5);
    verify2!(flag(&mut s, "#box", "checked"), "a tap checks it");
    verify2!(s.checks() == 1, "and says toggled");
    tap_item(&mut s, b, 0.5, 0.5);
    verify2!(!flag(&mut s, "#box", "checked"), "a second tap unchecks it");

    let dead = item(&mut s, "#deadBox");
    tap_item(&mut s, dead, 0.5, 0.5);
    verify2!(!flag(&mut s, "#deadBox", "checked"), "a disabled CheckBox does not check");

    // RadioButtons, exclusive because they are siblings.
    verify2!(flag(&mut s, "#radioA", "checked") && !flag(&mut s, "#radioB", "checked"), "the first radio is on");
    let rb = item(&mut s, "#radioB");
    tap_item(&mut s, rb, 0.5, 0.5);
    verify2!(flag(&mut s, "#radioB", "checked"), "tapping the second turns it on");
    verify2!(!flag(&mut s, "#radioA", "checked"), "...and the first off");
    tap_item(&mut s, rb, 0.5, 0.5);
    verify2!(flag(&mut s, "#radioB", "checked"), "tapping the one that is on leaves it on");

    // A ButtonGroup, over controls that are not siblings of each other's kind.
    let small = item(&mut s, "#small");
    tap_item(&mut s, small, 0.5, 0.5);
    verify2!(flag(&mut s, "#small", "checked"), "a group member checks");
    verify2!(s.prop("#sizes", "checkState") == "1", "the group says some are checked");
    let large = item(&mut s, "#large");
    tap_item(&mut s, large, 0.5, 0.5);
    verify2!(flag(&mut s, "#large", "checked") && !flag(&mut s, "#small", "checked"), "the group keeps one checked");
    // (an Item property: read through the group's own type, which reflection does not
    // carry)
    let sizes = item(&mut s, "#sizes");
    let named = s.cx().tree.instance::<ButtonGroup>(sizes).and_then(|h| h.try_update(s.cx(), |k, _| k.checked_button())).flatten();
    verify2!(named.is_some_and(|it| s.cx().tree.get(it).is_some()), "the group names the checked one");
    verify2!(named == large, "...and it is the one that was tapped");

    // Switch: `position` runs to the end rather than jumping.
    let flip = item(&mut s, "#flip");
    tap_item(&mut s, flip, 0.5, 0.5);
    verify2!(flag(&mut s, "#flip", "checked"), "a Switch toggles");
    verify2!(s.switches() == 1, "and says toggled");
    let p = num(&mut s, "#flip", "position");
    verify2!(p > 0.0 && p < 1.0, format!("its position is on its way (got {p})"));
    s.frames(20);
    let p = num(&mut s, "#flip", "position");
    verify2!(near(p, 1.0, 0.01), format!("and arrives (got {p})"));
});

rdil_test!(BasicTest, values, {
    let mut s = screen::<BasicTest>(2000.0);
    s.frames(4);

    // Slider: a press sets the value where it landed.
    verify2!(near(num(&mut s, "#slide", "value"), 50.0, 0.01), "the Slider starts where it was set");
    let slide = item(&mut s, "#slide");
    drag_item(&mut s, slide, 0.5, 0.9);
    let v = num(&mut s, "#slide", "value");
    verify2!(v > 70.0, format!("dragging it right raises the value (got {v})"));
    verify2!(s.moves() > 0, "and says moved");
    tap_item(&mut s, slide, 0.1, 0.5);
    verify2!(num(&mut s, "#slide", "value") < v, "a tap on the left lowers it");

    // A stepped slider snaps to its step.
    let stepped = item(&mut s, "#stepped");
    drag_item(&mut s, stepped, 0.5, 0.66);
    let v = num(&mut s, "#stepped", "value");
    verify2!(near(v - 2.0 * (v / 2.0).trunc(), 0.0, 0.001), format!("a stepped Slider lands on a step (got {v})"));

    // RangeSlider: the nearer handle moves, and they do not cross.
    verify2!(near(num(&mut s, "#range", "first_value"), 20.0, 0.01), "the range starts at 20");
    let range = item(&mut s, "#range");
    drag_item(&mut s, range, 0.2, 0.4);
    let (a, b) = (num(&mut s, "#range", "first_value"), num(&mut s, "#range", "second_value"));
    verify2!(a > 30.0, format!("the first handle follows the finger (got {a})"));
    verify2!(a <= b, "and does not pass the second");
    drag_item(&mut s, range, 0.8, 0.3);
    verify2!(num(&mut s, "#range", "second_value") >= num(&mut s, "#range", "first_value"), "nor the second the first");

    // Dial: pointing at the right-hand side is about three quarters along. A finger that
    // moves turns it -- a tap turns nothing, as on a touch screen -- and a move that
    // would throw it over half its range is the finger crossing the gap, which is ignored
    // (dial.dil). From 0 the finger goes round: the left side, the top, then the right.
    let dial = item(&mut s, "#dial");
    let d = frame_of(s.cx(), dial);
    s.press(1, d.x + d.w * 0.05, d.y + d.h * 0.5);
    s.frames(1);
    s.pointer_move(1, d.x + d.w * 0.5, d.y + d.h * 0.05);
    s.frames(1);
    s.pointer_move(1, d.x + d.w * 0.95, d.y + d.h * 0.5);
    s.frames(1);
    at(&mut s, d.x + d.w * 0.95, d.y + d.h * 0.5, false);
    let v = num(&mut s, "#dial", "value");
    verify2!(near(v, 83.0, 6.0), format!("the Dial follows where it is pointed (got {v})"));

    // SpinBox: the buttons step it, and it stops at its ends.
    verify2!(s.prop("#spin", "value") == "3", "the SpinBox starts at 3");
    let spin = item(&mut s, "#spin");
    let row = kid(s.cx(), spin, 1);
    let (minus, plus) = (kid(s.cx(), row, 0), kid(s.cx(), row, 2));
    tap_item(&mut s, plus, 0.5, 0.5);
    verify2!(s.prop("#spin", "value") == "4", "+ steps it up");
    verify2!(s.spins() == 1, "and says so");
    tap_item(&mut s, minus, 0.5, 0.5);
    tap_item(&mut s, minus, 0.5, 0.5);
    verify2!(s.prop("#spin", "value") == "2", "- steps it down");
    for _ in 0..4 {
        tap_item(&mut s, minus, 0.5, 0.5);
    }
    verify2!(s.prop("#spin", "value") == "0", "and stops at `from`");
    let shown = typed_in(s.cx(), spin);
    verify2!(shown == "0", format!("the number shown follows (got '{shown}')"));
});

rdil_test!(BasicTest, shown, {
    let mut s = screen::<BasicTest>(2000.0);
    s.frames(4);

    // ProgressBar: a quarter of the way. The track is ProgressTrack's own rectangle (bar ->
    // its holder -> the turn -> ProgressTrack -> track).
    let bar = item(&mut s, "#bar");
    let track = kids(s.cx(), bar, &[0, 0, 0, 0]);
    let fill = kid(s.cx(), track, 0);
    let ratio = |s: &mut rdil_test::screen::Screen<BasicTest>| frame_of(s.cx(), fill).w / frame_of(s.cx(), track).w;
    let r = ratio(&mut s);
    verify2!((r - 0.25).abs() <= 0.02, format!("a ProgressBar fills to its value (got {r})"));
    s.set_prop("#bar", "value", Value::Real(0.75));
    let r = ratio(&mut s);
    verify2!((r - 0.75).abs() <= 0.02, format!("...and follows it (got {r})"));

    // BusyIndicator: it draws while it runs, and asks for frames only then.
    let busy = item(&mut s, "#busy");
    verify2!(frame_of(s.cx(), busy).w >= 24.0, "a BusyIndicator has a size of its own");
    // (what the last frame asked for: each frame takes the tree's wants into the context)
    s.set_prop("#busy", "running", Value::Bool(false));
    s.frames(2);
    verify2!(s.cx().frame_wanted_in().is_none(), "a stopped BusyIndicator asks for no frames");
    s.set_prop("#busy", "running", Value::Bool(true));
    verify2!(s.cx().frame_wanted_in().is_some(), "a running one does");

    // What a control's artwork is put in must not clip it: a ring's stroke reaches the
    // edge of its box, and a holder that clipped shaved it into a square.
    let mut any_clip = false;
    for sel in ["#box", "#flip", "#slide", "#dial"] {
        let root = item(&mut s, sel);
        let h = kid(s.cx(), root, 0);
        let inner = kid(s.cx(), h, 0).or(h);
        any_clip |= inner.and_then(|i| s.cx().tree.get(i)).and_then(|n| n.container()).is_some_and(|c| c.clip);
    }
    verify2!(!any_clip, "no control clips its own artwork");

    // The button family.
    let tool = item(&mut s, "#tool");
    tap_item(&mut s, tool, 0.5, 0.5);
    verify2!(s.tool_clicks() == 1, "a ToolButton clicks");
    let round = item(&mut s, "#round");
    tap_item(&mut s, round, 0.5, 0.5);
    verify2!(s.round_clicks() == 1, "a RoundButton clicks");
    let rr = frame_of(s.cx(), round);
    verify2!((rr.w - rr.h).abs() <= 0.01, format!("...and is square ({}x{})", rr.w, rr.h));

    // DelayButton: held long enough, it activates.
    let delay = item(&mut s, "#delay");
    let db = frame_of(s.cx(), delay);
    at(&mut s, db.x + db.w * 0.5, db.y + db.h * 0.5, true);
    s.frames(20); // 320 ms, over its 200 ms delay
    let p = num(&mut s, "#delay", "progress");
    verify2!(p >= 1.0, format!("a DelayButton fills up while held (got {p})"));
    verify2!(s.delays() == 1, "and activates");
    at(&mut s, db.x + db.w * 0.5, db.y + db.h * 0.5, false);

    // Label, Pane, Frame, GroupBox: each shows what was written inside it, and is as tall
    // as that plus its padding.
    let caption = item(&mut s, "#caption");
    verify2!(text_of(s.cx(), caption) == "Volume", "a Label shows its text");
    // And is as big as that text: a Label whose Text fills it has no content size of its
    // own, so it works one out.
    let cf = frame_of(s.cx(), caption);
    verify2!(cf.h > 6.0, "and is as tall as it");
    verify2!(cf.w > 20.0, "and as wide");
    let pane = item(&mut s, "#pane");
    verify2!(text_of(s.cx(), pane) == "in a pane", "a Pane holds what is written in it");
    let pt = text_in(s.cx(), pane);
    verify2!(frame_of(s.cx(), pane).h > frame_of(s.cx(), pt).h, "...with room around it");
    let fr = item(&mut s, "#frame");
    verify2!(text_of(s.cx(), fr) == "in a frame", "a Frame holds its content");
    let rim = kids(s.cx(), fr, &[0, 0]);
    let border = |s: &mut rdil_test::screen::Screen<BasicTest>, it: Option<rdil_ui::ItemId>| it.and_then(|i| s.cx().tree.get(i)).and_then(|n| n.container()).map(|c| c.panel.border);
    verify2!(border(&mut s, rim).is_some_and(|b| b > 0.0), "a Frame has a rim and a Pane does not");
    let pane_rim = kids(s.cx(), pane, &[0, 0]);
    verify2!(border(&mut s, pane_rim) == Some(0.0), "...which is the difference between them");
    let gb = item(&mut s, "#groupBox");
    verify2!(text_of(s.cx(), gb) == "Network", "a GroupBox shows its title first");
});

// Tab goes through a RangeSlider's two handles on the way forwards and on the way back:
// come to with Shift+Tab it starts on the second (DIL's
// range_slider_handles_are_stops_both_ways, ported in R18's audit).
rdil_test!(BasicTest, range_slider_handles_are_stops_both_ways, {
    use rdil_ui::keys::{Key_Backtab, Key_Left, Key_Tab, ShiftModifier};
    let mut s = screen::<BasicTest>(900.0);
    s.frames(3);
    let stepped = item(&mut s, "#stepped");
    if let Some(it) = stepped {
        s.cx().tree.force_active_focus(it);
    }
    s.frames(2);
    let focused = |s: &mut rdil_test::screen::Screen<BasicTest>| (flag(s, "#range", "first_focused"), flag(s, "#range", "second_focused"));

    s.key(Key_Tab, 0, "");
    s.frames(2);
    verify2!(focused(&mut s) == (true, false), "Tab comes to the first handle");
    s.key(Key_Tab, 0, "");
    s.frames(2);
    verify2!(focused(&mut s).1, "then to the second");
    s.key(Key_Tab, 0, "");
    s.frames(2);
    verify2!(focused(&mut s) == (false, false), "then leaves the slider");

    s.key(Key_Backtab, ShiftModifier, "");
    s.frames(2);
    verify2!(focused(&mut s) == (false, true), "Shift+Tab comes back to the second handle");
    let second = num(&mut s, "#range", "second_value");
    s.key(Key_Left, 0, "");
    s.frames(2);
    verify2!(num(&mut s, "#range", "second_value") < second, "which is the one the arrows move");
    s.key(Key_Backtab, ShiftModifier, "");
    s.frames(2);
    verify2!(focused(&mut s).0, "then to the first");
    s.key(Key_Backtab, ShiftModifier, "");
    s.frames(2);
    verify2!(focused(&mut s) == (false, false), "then leaves it the way it came");
    let root = s.root();
    verify2!(s.cx().tree.active_focus_item(root).is_some(), "for what is before it");
});

rdil_test_main!();
