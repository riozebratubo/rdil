//! A TextArea in a ScrollView, as an app's profile text editor holds one: text that
//! overflows the 200 dp view scrolls under a finger, as the does (2026-10-05) -- DIL's
//! tests/regress/textarea-scroll-1005/textarea_scroll_probe_dtest.cpp against
//! screens/textarea-scroll-probe.dil.

use rdil_test::screen::{Screen, ScreenOptions};
use rdil_test::{expect2, rdil_test, rdil_test_main};
use rdil_test_controls::style::text_area::TextArea;
use rdil_test_controls::style::textarea_scroll_probe::TextAreaScrollProbe;
use rdil_ui::generated::NoUp;
use rdil_ui::keys::*;
use rdil_ui::{Ctx, Cx, ItemId, Rect};

type P = TextAreaScrollProbe;
type S = Screen<P>;

fn screen() -> S {
    let mut s: S = Screen::with(ScreenOptions { width: 420.0, height: 900.0, scale: 1.0, ..Default::default() });
    expect2!(s.settle(2000), "the screen settles");
    s
}

fn call(s: &mut S, f: fn(&mut P, &mut Cx, &Ctx, &mut NoUp)) {
    s.call_with(|k, cx, c| f(k, cx, c, &mut NoUp));
}

fn dump(s: &mut S, when: &str) {
    let (r, t) = (s.rect("#contentScroll"), s.rect("#textAreaProfile"));
    println!("  [{when}] view {r:?} area {t:?} offset {:.1} contentH {:.1} taH {:.1} implicitH {:.1} contentHeight {:.1}", s.sv_offset(), s.sv_content_h(), s.ta_h(), s.ta_implicit_h(), s.ta_content_h());
}

fn drag_up(s: &mut S) {
    let r = s.rect("#contentScroll");
    s.swipe_at(r.x + r.w * 0.5, r.y + r.h - 20.0, 0.0, -150.0, 400);
    s.settle(2000);
}

/// One of the TextArea's own items, picked by `f`.
fn area_part(s: &mut S, f: fn(&TextArea) -> ItemId) -> Option<ItemId> {
    let it = s.find("#textAreaProfile").item();
    let mut out = None;
    s.call_with(|_, cx, _| {
        if let Some(comp) = it.and_then(|i| cx.tree.component_of(i)) {
            out = comp.with(cx, |k, _| k.as_any_mut().downcast_mut::<TextArea>().map(|k| f(k))).flatten();
        }
    });
    out
}

rdil_test!(TextAreaScroll, many_lines_scroll, {
    let mut s = screen();
    call(&mut s, |k, cx, c, up| k.fn_dil_p_set_many_lines(cx, c, up));
    expect2!(s.settle(2000), "the text settles");
    dump(&mut s, "40 lines");
    expect2!(s.ta_h() > 300.0, "the area grows past the 200 dp view");
    drag_up(&mut s);
    dump(&mut s, "after drag");
    expect2!(s.sv_offset() > 50.0, "a finger drag scrolls it");
});

rdil_test!(TextAreaScroll, long_line_scroll, {
    let mut s = screen();
    call(&mut s, |k, cx, c, up| k.fn_dil_p_set_one_long_line(cx, c, up));
    expect2!(s.settle(2000), "the text settles");
    expect2!(s.ta_h() > 300.0, "the wrapped area grows past the 200 dp view");
    drag_up(&mut s);
    expect2!(s.sv_offset() > 50.0, "a finger drag scrolls it");
});

rdil_test!(TextAreaScroll, wheel_scrolls, {
    let mut s = screen();
    call(&mut s, |k, cx, c, up| k.fn_dil_p_set_one_long_line(cx, c, up));
    expect2!(s.settle(2000), "the text settles");
    let r = s.rect("#contentScroll");
    s.wheel(r.x + r.w * 0.5, r.y + r.h * 0.5, 0.0, -1.0);
    s.settle(2000);
    expect2!(s.sv_offset() > 10.0, "a wheel notch scrolls it");
});

rdil_test!(TextAreaScroll, filled_while_hidden, {
    let mut s = screen();
    call(&mut s, |k, cx, c, up| k.fn_hide(cx, c, up));
    s.settle(2000);
    call(&mut s, |k, cx, c, up| k.fn_dil_p_set_one_long_line(cx, c, up));
    s.settle(2000);
    call(&mut s, |k, cx, c, up| k.fn_show(cx, c, up));
    expect2!(s.settle(2000), "the page settles");
    expect2!(s.ta_h() > 300.0, "the wrapped area grows past the view");
    drag_up(&mut s);
    expect2!(s.sv_offset() > 50.0, "a finger drag scrolls it");
});

// Typing a new line past the bottom of the view: the view follows the caret down.
rdil_test!(TextAreaScroll, typing_follows_caret, {
    let mut s = screen();
    call(&mut s, |k, cx, c, up| k.fn_focus_it(cx, c, up));
    s.frames(5);
    for i in 0..12 {
        s.type_text(&format!("line {i}"));
        s.key(Key_Return, 0, "\n");
        s.frames(4);
    }
    s.frames(5);
    dump(&mut s, "typed 12 lines");
    let (v, t) = (s.rect("#contentScroll"), s.rect("#textAreaProfile"));
    expect2!(s.ta_h() as f32 > v.h + 10.0, "the typed lines overflow the view");
    expect2!(t.y + t.h <= v.y + v.h + 1.0, "the view followed the caret to the bottom");
});

rdil_test!(TextAreaScroll, wheel_scrolls_focused, {
    let mut s = screen();
    call(&mut s, |k, cx, c, up| k.fn_dil_p_set_many_lines(cx, c, up));
    call(&mut s, |k, cx, c, up| k.fn_focus_it(cx, c, up));
    s.frames(60);
    let was = s.sv_offset();
    let r = s.rect("#contentScroll");
    // Written text opens at its top, the caret on line 1: the wheel goes away from it.
    s.wheel(r.x + r.w * 0.5, r.y + r.h * 0.5, 0.0, -1.0);
    s.frames(60);
    expect2!(s.sv_offset() > was + 10.0, format!("a wheel notch scrolls it while focused, and it stays: {was} -> {}", s.sv_offset()));
});

rdil_test!(TextAreaScroll, focused_scroll, {
    let mut s = screen();
    call(&mut s, |k, cx, c, up| k.fn_dil_p_set_many_lines(cx, c, up));
    call(&mut s, |k, cx, c, up| k.fn_focus_it(cx, c, up));
    s.frames(60); // focused, the caret blinks: never settles
    let was = s.sv_offset();
    let r = s.rect("#contentScroll");
    s.swipe_at(r.x + r.w * 0.5, r.y + r.h - 20.0, 0.0, -150.0, 400);
    s.advance(1000);
    expect2!(s.sv_offset() > was + 50.0, format!("a finger drag scrolls it while focused, and it stays: {was} -> {}", s.sv_offset()));
});

// A TextArea's background to the Flickable it is in: the box stays on the view.
rdil_test!(TextAreaScroll, box_stays_on_view, {
    let mut s = screen();
    call(&mut s, |k, cx, c, up| k.fn_dil_p_set_many_lines(cx, c, up));
    expect2!(s.settle(2000), "the text settles");
    drag_up(&mut s);
    expect2!(s.sv_offset() > 50.0, "a finger drag scrolls it");
    let v = s.rect("#contentScroll");
    let b = area_part(&mut s, |k| k.box_holder()).map_or(Rect::default(), |b| s.cx().tree.frame(b));
    println!("  box {b:?}");
    expect2!((b.y - v.y).abs() < 1.0 && (b.h - v.h).abs() < 1.0, format!("the box is the view's, not the text's (box {b:?}, view {v:?})"));
});

// The caret's touch handle goes once its line has left the view, and comes back with it.
rdil_test!(TextAreaScroll, handle_hides_out_of_view, {
    let mut s = screen();
    call(&mut s, |k, cx, c, up| k.fn_dil_p_set_many_lines(cx, c, up));
    expect2!(s.settle(2000), "the text settles");
    let v = s.rect("#contentScroll");
    s.tap_at(v.x + 40.0, v.y + 30.0); // a finger: the caret on line 1 gets its handle
    s.frames(5);
    let Some(edit) = area_part(&mut s, |k| k.edit()) else {
        expect2!(false, "the area's editor");
        return;
    };
    let shown = |s: &mut S| s.cx().tree.text_input(edit).is_some_and(|t| t.handles_shown());
    let handle = |s: &mut S| s.cx().tree.text_handle_rect(edit, 0);
    expect2!(shown(&mut s), "a tap shows the caret's handle");
    expect2!(handle(&mut s).w > 0.0, format!("the handle is placed while its line shows: {:?}", handle(&mut s)));
    for _ in 0..2 {
        s.swipe_at(v.x + v.w * 0.5, v.y + v.h - 20.0, 0.0, -150.0, 400);
        s.frames(60);
    }
    dump(&mut s, "dragged up twice");
    expect2!(shown(&mut s), "a drag leaves the handle up (only hidden)");
    expect2!(handle(&mut s).w <= 0.0, format!("the handle is gone once its line has left the view: {:?}", handle(&mut s)));
    call(&mut s, |k, cx, c, up| k.fn_scroll_top(cx, c, up));
    s.frames(5);
    expect2!(handle(&mut s).w > 0.0, "and back with it");
});

rdil_test_main!();
