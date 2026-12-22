//! EditableToolBar (DIL's tests/controls-core/editable_toolbar_1121_probe_dtest.cpp,
//! review 2026-11-21c), against
//! screens/editable-toolbar-1121-probe.dil (its native bodies in Rust).
//!
//! The probe's bar: a b | c d(d1 d2) and a pinned e, each 40 wide, no padding or spacing,
//! in a 400 dp row: a 0, b 40, the divider 80 (1 wide), c 81, d1 121, d2 161, e at the
//! right-hand end (360). The picture case needs `--features grab`.

use rdil_test::screen::{Screen, ScreenOptions};
use rdil_test::{expect, expect_compare, rdil_test, rdil_test_main};
use rdil_test_controls::style::editable_toolbar_1121_probe::EditableToolbar1121;
use rdil_ui::generated::NoUp;
use rdil_ui::input::{InputKind, LEFT_BUTTON, PointerDevice};
use rdil_ui::{Ctx, Cx};

type P = EditableToolbar1121;
type S = Screen<P>;

fn opts(h: f32) -> ScreenOptions {
    ScreenOptions { width: 400.0, height: h, scale: 1.0, ..Default::default() }
}

fn screen() -> S {
    Screen::with(opts(60.0))
}

fn tall() -> S {
    Screen::with(opts(320.0))
}

/// What a probe function gives, read in a call (a frame first, as DIL's call_with).
fn get<R: Default>(s: &mut S, f: impl FnOnce(&mut P, &mut Cx, &Ctx) -> R) -> R {
    let mut v = R::default();
    s.call_with(|k, cx, c| v = f(k, cx, c));
    v
}

fn text(s: &mut S, f: fn(&mut P, &mut Cx, &Ctx) -> String) -> String {
    get(s, f)
}

fn at(s: &mut S, which: &str) -> f64 {
    get(s, |k, cx, c| k.fn_at(cx, c, &mut NoUp, which.to_string()))
}

fn divs(s: &mut S) -> i32 {
    get(s, |k, cx, c| k.fn_divs(cx, c, &mut NoUp))
}

fn more(s: &mut S) -> bool {
    get(s, |k, cx, c| k.fn_more_shown(cx, c, &mut NoUp))
}

fn set_order(s: &mut S, o: &str, k: &str) {
    s.call_with(|p, cx, c| p.fn_dil_p_set_order(cx, c, &mut NoUp, o.to_string(), k.to_string()));
    s.frames(3);
}

fn keys(k: &mut P, cx: &mut Cx, c: &Ctx) -> String {
    k.fn_keys_text(cx, c, &mut NoUp)
}

fn defaults(k: &mut P, cx: &mut Cx, c: &Ctx) -> String {
    k.fn_defaults_text(cx, c, &mut NoUp)
}

fn cut(k: &mut P, cx: &mut Cx, c: &Ctx) -> String {
    k.fn_cut_text(cx, c, &mut NoUp)
}

fn deleted(k: &mut P, cx: &mut Cx, c: &Ctx) -> String {
    k.fn_deleted_text(cx, c, &mut NoUp)
}

fn saved(k: &mut P, cx: &mut Cx, c: &Ctx) -> String {
    k.fn_saved_text(cx, c, &mut NoUp)
}

fn run(s: &mut S, f: fn(&mut P, &mut Cx, &Ctx, &mut NoUp)) {
    s.call_with(|k, cx, c| f(k, cx, c, &mut NoUp));
}

// The written order is the default, a marker its divider; e stays at the end.
rdil_test!(EditableToolbar1121, written_order_is_the_default, {
    let mut s = screen();
    s.frames(3);
    expect_compare!(text(&mut s, defaults), "a,b,div,c,d");
    expect_compare!(text(&mut s, keys), "a,b,div,c,d");
    expect_compare!(at(&mut s, "a"), 0.0);
    expect_compare!(at(&mut s, "b"), 40.0);
    expect_compare!(divs(&mut s), 1);
    expect_compare!(at(&mut s, "c"), 81.0);
    expect_compare!(at(&mut s, "d1"), 121.0);
    expect_compare!(at(&mut s, "d2"), 161.0);
    expect_compare!(at(&mut s, "e"), 360.0);
    expect!(!more(&mut s));
});

// A saved order: the group moves as one, a deleted piece is gone, a piece that may not be
// deleted comes back after its default neighbour, an unknown key is dropped.
rdil_test!(EditableToolbar1121, saved_order_is_merged, {
    let mut s = screen();
    s.frames(3);
    set_order(&mut s, "d,zz,a", "a,b,c,d");
    expect_compare!(text(&mut s, keys), "d,a,c");
    expect_compare!(at(&mut s, "d1"), 0.0);
    expect_compare!(at(&mut s, "d2"), 40.0);
    expect_compare!(at(&mut s, "a"), 80.0);
    expect_compare!(at(&mut s, "c"), 120.0);
    expect_compare!(at(&mut s, "b"), -1.0);
    expect_compare!(divs(&mut s), 0);
    expect_compare!(text(&mut s, deleted), "b");
    // A key it never knew of (b, not in known) is new: put in after a.
    set_order(&mut s, "d,a", "a,c,d");
    expect_compare!(text(&mut s, keys), "d,a,b,c");
});

// A divider at either end or next to another is not shown.
rdil_test!(EditableToolbar1121, divider_rule, {
    let mut s = screen();
    s.frames(3);
    set_order(&mut s, "div,a,div,div,b,div", "a,b,c,d");
    expect_compare!(divs(&mut s), 1);
    expect_compare!(at(&mut s, "a"), 0.0);
    expect_compare!(at(&mut s, "b"), 41.0);
    // (c, which may not be deleted, came back after b; d was deleted.)
    expect_compare!(text(&mut s, keys), "div,a,div,div,b,c,div");
    // b hidden by the app: one divider still between a and c.
    s.between(|k, cx, c| k.set_show_b(cx, c, false));
    s.frames(3);
    expect_compare!(divs(&mut s), 1);
    expect_compare!(at(&mut s, "c"), 41.0);
});

// Too narrow: the rightmost pieces go into ⋯, each item of a group a row of its own by its
// action; wide again, they come back.
rdil_test!(EditableToolbar1121, overflow_goes_into_more, {
    let mut s = screen();
    s.frames(3);
    s.between(|k, cx, c| k.set_bar_w(cx, c, 200.0));
    s.frames(4);
    expect!(more(&mut s));
    expect_compare!(at(&mut s, "d1"), -1.0);
    expect_compare!(at(&mut s, "d2"), -1.0);
    // a b | c d1 d2 is 201 dp with e's 40 and ⋯ (material's ToolButton, over 40): d goes
    // first, then c; the divider, with nothing after it, goes too.
    expect_compare!(text(&mut s, cut), "c,d1,d2");
    expect_compare!(at(&mut s, "c"), -1.0);
    expect_compare!(at(&mut s, "b"), 40.0);
    expect_compare!(divs(&mut s), 0);
    expect_compare!(get(&mut s, |k, cx, c| k.fn_text_a(cx, c, &mut NoUp)), "Ay");
    s.between(|k, cx, c| k.set_bar_w(cx, c, 400.0));
    s.frames(4);
    expect!(!more(&mut s));
    expect_compare!(at(&mut s, "d1"), 121.0);
    expect_compare!(text(&mut s, cut), "");
});

// Arranged: a copy of the order is edited; save() hands it back with what it was made
// against; the default order is saved as empty lists.
rdil_test!(EditableToolbar1121, edit_and_save, {
    let mut s = screen();
    s.frames(3);
    run(&mut s, |k, cx, c, up| k.fn_edit(cx, c, up));
    s.frames(3);
    s.call_with(|k, cx, c| k.fn_move(cx, c, &mut NoUp, 0, 2));
    s.frames(3);
    expect_compare!(text(&mut s, keys), "b,div,a,c,d");
    expect_compare!(at(&mut s, "b"), 0.0);
    s.call_with(|k, cx, c| k.fn_insert(cx, c, &mut NoUp, 0, "div".to_string()));
    s.call_with(|k, cx, c| k.fn_remove(cx, c, &mut NoUp, 4)); // c: fixed, but removed() is the list's own
    s.frames(3);
    run(&mut s, |k, cx, c, up| k.fn_save(cx, c, up));
    s.frames(3);
    expect_compare!(text(&mut s, saved), "b,div,div,a,d|a,b,c,d");
    // c may not be deleted: the merge puts it back, after b.
    expect_compare!(text(&mut s, keys), "b,c,div,div,a,d");
    // Reset to default and save: empty lists.
    run(&mut s, |k, cx, c, up| k.fn_edit(cx, c, up));
    run(&mut s, |k, cx, c, up| k.fn_reset(cx, c, up));
    run(&mut s, |k, cx, c, up| k.fn_save(cx, c, up));
    s.frames(3);
    expect_compare!(text(&mut s, saved), "|");
    expect_compare!(text(&mut s, keys), "a,b,div,c,d");
});

// Discard drops the copy.
rdil_test!(EditableToolbar1121, discard, {
    let mut s = screen();
    s.frames(3);
    run(&mut s, |k, cx, c, up| k.fn_edit(cx, c, up));
    s.call_with(|k, cx, c| k.fn_move(cx, c, &mut NoUp, 0, 3));
    s.frames(2);
    run(&mut s, |k, cx, c, up| k.fn_discard(cx, c, up));
    s.frames(3);
    expect_compare!(text(&mut s, keys), "a,b,div,c,d");
    expect_compare!(at(&mut s, "a"), 0.0);
});

// Arranged: every divider is a handle (10 dp), every piece shown, e pinned over the pieces
// in a bar too narrow for them, the pieces ending where it begins.
rdil_test!(EditableToolbar1121, edit_mode_geometry, {
    let mut s = screen();
    s.frames(3);
    run(&mut s, |k, cx, c, up| k.fn_edit(cx, c, up));
    s.frames(4);
    expect_compare!(at(&mut s, "b"), 40.0);
    expect_compare!(at(&mut s, "c"), 90.0); // the divider's handle: 10
    expect_compare!(at(&mut s, "e"), 360.0);
    s.between(|k, cx, c| k.set_bar_w(cx, c, 150.0));
    s.frames(4);
    expect_compare!(at(&mut s, "e"), 110.0); // pinned at the right-hand edge
    expect_compare!(at(&mut s, "d2"), 170.0); // still laid out, under it / cut at the edge
    expect_compare!(get(&mut s, |k, cx, c| k.fn_edit_right(cx, c)), 110.0);
    expect!(!more(&mut s));
});

// An app Repeater among the pieces refills the bar's row when its count changes: the
// order, ⋯ and the bar's own items survive it.
rdil_test!(EditableToolbar1121, repeater_refill_keeps_the_order, {
    let mut s = screen();
    s.frames(3);
    expect_compare!(get(&mut s, |k, cx, c| k.fn_keys2(cx, c, &mut NoUp)), "x,r0,r1,y");
    s.between(|k, cx, c| k.set_order2(cx, c, ["y", "r1", "x", "r0"].map(String::from).to_vec()));
    s.frames(3);
    expect_compare!(get(&mut s, |k, cx, c| k.fn_x2(cx, c, &mut NoUp, "y".into())), 0.0);
    expect_compare!(get(&mut s, |k, cx, c| k.fn_x2(cx, c, &mut NoUp, "x".into())), 50.0); // y 30 + r1 20
    let before = get(&mut s, |k, cx, c| k.fn_kids2(cx, c, &mut NoUp));
    s.between(|k, cx, c| k.set_reps(cx, c, 3)); // r2 is new: it goes after r1, its default neighbour
    s.frames(4);
    expect_compare!(get(&mut s, |k, cx, c| k.fn_keys2(cx, c, &mut NoUp)), "y,r1,r2,x,r0");
    expect_compare!(get(&mut s, |k, cx, c| k.fn_x2(cx, c, &mut NoUp, "y".into())), 0.0);
    expect_compare!(get(&mut s, |k, cx, c| k.fn_x2(cx, c, &mut NoUp, "x".into())), 70.0);
    let after = get(&mut s, |k, cx, c| k.fn_kids2(cx, c, &mut NoUp));
    expect_compare!(after, before + 2); // r2, and an outline for the fifth piece
});

// The model variant: rows in order, "div" a default divider, a group one piece by its
// group, `fixed` and `disabled` as written.
rdil_test!(EditableToolbar1121, model_variant, {
    let mut s = screen();
    s.frames(3);
    expect_compare!(get(&mut s, |k, cx, c| k.fn_defaults3(cx, c, &mut NoUp)), "back,div,copy,zoom");
    expect_compare!(get(&mut s, |k, cx, c| k.fn_fixed3(cx, c, &mut NoUp)), "zoom");
    expect_compare!(get(&mut s, |k, cx, c| k.fn_text3(cx, c, &mut NoUp, "zoomOut".into())), "Out");
    expect!(get(&mut s, |k, cx, c| k.fn_enabled3(cx, c, &mut NoUp, "copy".into())));
    // a delegate of its own: the same pieces
    expect_compare!(get(&mut s, |k, cx, c| k.fn_defaults4(cx, c, &mut NoUp)), "one,two");
    s.between(|k, cx, c| k.set_copy_off(cx, c, true));
    s.frames(3);
    expect!(!get(&mut s, |k, cx, c| k.fn_enabled3(cx, c, &mut NoUp, "copy".into())));
});

// A piece gone into ⋯ is neither drawn nor hit where it last was (d1 is red).
#[cfg(feature = "grab")]
rdil_test!(EditableToolbar1121, cut_piece_is_not_drawn, {
    let mut s = screen();
    s.frames(3);
    let red_at = |s: &S, x: i32, y: i32| {
        let b = s.grab();
        let i = ((y * b.w + x) * 4) as usize;
        b.rgba[i] > 200 && b.rgba[i + 1] < 60 && b.rgba[i + 2] < 60
    };
    expect!(red_at(&s, 140, 15)); // d1 at 121..161
    s.between(|k, cx, c| k.set_bar_w(cx, c, 200.0));
    s.frames(4);
    expect_compare!(at(&mut s, "d1"), -1.0);
    for x in (0..200).step_by(4) {
        expect!(!red_at(&s, x, 15));
    }
});

// ---- review 2026-11-21c (tests/regress/controls-1121c/findings.md) ----

fn opacity(s: &mut S, which: &str) -> f64 {
    get(s, |k, cx, c| k.fn_opacity_of(cx, c, &mut NoUp, which.to_string()))
}

/// A mouse event at (x, y) dp, and the frame that routes it (DIL's press/move/release with
/// a device).
fn mouse(s: &mut S, kind: InputKind, x: f32, y: f32) {
    s.input(kind, 1, x, y, PointerDevice::Mouse, LEFT_BUTTON);
    s.frame();
}

// #1: a piece dragged past its neighbour stays the faint one at its new place.
rdil_test!(EditableToolbar1121, drag_keeps_the_dragged_piece_faint, {
    let mut s = screen();
    s.frames(3);
    run(&mut s, |k, cx, c, up| k.fn_edit(cx, c, up));
    s.frames(3);
    mouse(&mut s, InputKind::Press, 20.0, 20.0);
    mouse(&mut s, InputKind::Move, 30.0, 20.0);
    s.frames(2);
    expect!(opacity(&mut s, "a") < 0.5);
    mouse(&mut s, InputKind::Move, 65.0, 20.0); // past b's middle (60): a goes after b
    s.frames(3);
    expect_compare!(text(&mut s, keys), "b,a,div,c,d");
    expect!(opacity(&mut s, "a") < 0.5);
    expect_compare!(opacity(&mut s, "b"), 1.0);
    mouse(&mut s, InputKind::Release, 65.0, 20.0);
    s.frames(2);
    expect_compare!(opacity(&mut s, "a"), 1.0);
    expect_compare!(opacity(&mut s, "b"), 1.0);
});

// #6: a press taken away mid-drag leaves nothing faint.
rdil_test!(EditableToolbar1121, cancelled_drag_ends, {
    let mut s = screen();
    s.frames(3);
    run(&mut s, |k, cx, c, up| k.fn_edit(cx, c, up));
    s.frames(3);
    mouse(&mut s, InputKind::Press, 20.0, 20.0);
    mouse(&mut s, InputKind::Move, 30.0, 20.0);
    s.frames(2);
    expect!(opacity(&mut s, "a") < 0.5);
    s.cancel_input();
    s.frames(2);
    expect_compare!(opacity(&mut s, "a"), 1.0);
});

// #3, #4, #5: a stretching piece shrinks before anything goes into ⋯; a group is one ⋯
// row; a group is named by its items or its groupText.
rdil_test!(EditableToolbar1121, stretch_group_rows_and_names, {
    let mut s = tall();
    s.frames(3);
    expect_compare!(get(&mut s, |k, cx, c| k.fn_cut5(cx, c, &mut NoUp)), "");
    expect_compare!(get(&mut s, |k, cx, c| k.fn_w5(cx, c, &mut NoUp)), 80.0); // 200 - a 40 - g 80
    s.between(|k, cx, c| k.set_bar5_w(cx, c, 140.0));
    s.frames(4);
    expect_compare!(get(&mut s, |k, cx, c| k.fn_cut5(cx, c, &mut NoUp)), "g");
    expect_compare!(get(&mut s, |k, cx, c| k.fn_text5(cx, c, &mut NoUp, "g".into())), "G one, G two");
    expect_compare!(get(&mut s, |k, cx, c| k.fn_text3g(cx, c, &mut NoUp)), "Zoom");
});

// #8, #9, #11: where a menu inserts; overflow off in a short bar pins the end items at the
// end, clips the row, and a press between them is nobody's.
rdil_test!(EditableToolbar1121, slot_and_pinned_ends_with_overflow_off, {
    let mut s = tall();
    s.frames(3);
    run(&mut s, |k, cx, c, up| k.fn_edit6(cx, c, up));
    s.frames(3);
    let slots = get(&mut s, |k, cx, c| [20.0, 45.0, 95.0, 145.0].map(|x| k.fn_slot6(cx, c, &mut NoUp, x)));
    expect_compare!(slots[0], 1); // on p1
    expect_compare!(slots[1], 1); // between p1 and p2
    expect_compare!(slots[2], 2); // between p2 and p3
    expect_compare!(slots[3], 3); // past p3
    run(&mut s, |k, cx, c, up| k.fn_discard6(cx, c, up));
    s.frames(2);
    s.between(|k, cx, c| k.set_over6(cx, c, false));
    s.between(|k, cx, c| k.set_bar6_w(cx, c, 150.0));
    s.frames(4);
    expect!(get(&mut s, |k, cx, c| k.fn_clip6(cx, c, &mut NoUp)));
    expect_compare!(get(&mut s, |k, cx, c| k.fn_x6(cx, c, &mut NoUp, "e62".into())), 110.0);
    expect_compare!(get(&mut s, |k, cx, c| k.fn_x6(cx, c, &mut NoUp, "e61".into())), 60.0);
    s.tap_at(20.0, 220.0); // p1: heard
    s.frames(2);
    expect_compare!(s.hits6(), 1);
    s.tap_at(105.0, 220.0); // between e61 and e62, over p3: nobody's
    s.frames(2);
    expect_compare!(s.hits6(), 1);
});

// #2: right to left, the end item is at the left-hand end; arranged in a short bar it is
// pinned there and the pieces' part is right of it.
rdil_test!(EditableToolbar1121, right_to_left, {
    let mut s = tall();
    s.frames(3);
    let x7 = |s: &mut S, w: &str| get(s, |k, cx, c| k.fn_x7(cx, c, &mut NoUp, w.to_string()));
    expect_compare!(x7(&mut s, "e"), 0.0);
    expect_compare!(x7(&mut s, "a"), 360.0);
    expect_compare!(x7(&mut s, "c"), 280.0);
    run(&mut s, |k, cx, c, up| k.fn_edit7(cx, c, up));
    s.between(|k, cx, c| k.set_bar7_w(cx, c, 120.0));
    s.frames(4);
    expect_compare!(x7(&mut s, "e"), 0.0);
    expect_compare!(x7(&mut s, "a"), 80.0);
    let (r, rtl) = get(&mut s, |k, cx, c| (k.fn_edit_right7(cx, c), k.fn_rtl7(cx, c)));
    expect!(rtl);
    expect_compare!(r, 40.0);
});

rdil_test_main!();
