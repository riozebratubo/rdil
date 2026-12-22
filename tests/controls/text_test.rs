//! v10 stage 3: the text controls, the combo box and the list delegates (DIL's
//! tests/controls-core/text_dtest.cpp), against screens/text-test.dil, at scale 1 and 16 ms
//! frames, in either style.

use rdil_test::screen::{Screen, ScreenOptions};
use rdil_test::{expect2, rdil_test, rdil_test_main};
use rdil_test_controls::style::text_area::TextArea;
use rdil_test_controls::style::text_field::TextField;
use rdil_test_controls::style::text_test::TextTest;
use rdil_ui::generated::NoUp;
use rdil_ui::Rect;

type S = Screen<TextTest>;
const REGION: Rect = Rect { x: 0.0, y: 0.0, w: 400.0, h: 2000.0 };

fn screen() -> S {
    rdil_test_controls::install_font();
    Screen::with(ScreenOptions { width: REGION.w, height: REGION.h, scale: 1.0, dt: 0.016, start: 0.0 })
}

fn tap(s: &mut S, sel: &str, fx: f32, fy: f32) {
    let r = s.rect(sel);
    s.tap_at(r.x + r.w * fx, r.y + r.h * fy);
}

/// A drag along one axis, `per_step` frames at each of four steps -- slow enough that a
/// SwipeDelegate sees a drag rather than a flick.
fn drag(s: &mut S, sel: &str, from_x: f32, to_x: f32, per_step: usize) {
    let r = s.rect(sel);
    let y = r.y + r.h * 0.5;
    s.press(1, r.x + r.w * from_x, y);
    if per_step > 1 {
        s.frames(per_step - 1);
    }
    for i in 1..=4 {
        let t = i as f32 / 4.0;
        s.pointer_move(1, r.x + r.w * (from_x + (to_x - from_x) * t), y);
        if per_step > 1 {
            s.frames(per_step - 1);
        }
    }
    s.release(1, r.x + r.w * to_x, y);
}

/// What a held TextField answers -- an alias of its editor, which reflection's prop()
/// cannot reach without the tree -- read inside a frame of its own.
fn field<R: Default>(s: &mut S, sel: &str, f: impl FnOnce(&mut TextField, &mut rdil_ui::Cx, &rdil_ui::Ctx) -> R) -> R {
    let it = s.find(sel).item();
    let mut out = R::default();
    s.call_with(|_, cx, c| {
        // (the control as its own type, through reflection's tag of it)
        if let Some(comp) = it.and_then(|i| cx.tree.component_of(i))
            && let Some(Some(v)) = comp.with(cx, |k, cx| k.as_any_mut().downcast_mut::<TextField>().map(|k| f(k, cx, c)))
        {
            out = v;
        }
    });
    out
}

fn area<R: Default>(s: &mut S, sel: &str, f: impl FnOnce(&mut TextArea, &mut rdil_ui::Cx, &rdil_ui::Ctx) -> R) -> R {
    let it = s.find(sel).item();
    let mut out = R::default();
    s.call_with(|_, cx, c| {
        // (the control as its own type, through reflection's tag of it)
        if let Some(comp) = it.and_then(|i| cx.tree.component_of(i))
            && let Some(Some(v)) = comp.with(cx, |k, cx| k.as_any_mut().downcast_mut::<TextArea>().map(|k| f(k, cx, c)))
        {
            out = v;
        }
    });
    out
}

fn num(s: &mut S, sel: &str, name: &str) -> f64 {
    s.prop(sel, name).parse().unwrap_or(f64::NAN)
}

rdil_test!(Text, text_controls, {
    let mut s = screen();
    s.frames(4);
    // A TextField shows what it is given, and takes focus from a tap anywhere in its box.
    field(&mut s, "#name", |k, cx, c| k.set_text(cx, c, "Ada".into()));
    s.frames(2);
    let t = field(&mut s, "#name", |k, cx, c| k.text(cx, c));
    expect2!(t == "Ada", format!("a TextField's text goes through to its editor (got '{t}')"));
    let n = field(&mut s, "#name", |k, cx, c| k.length(cx, c));
    expect2!(n == 3, format!("...and so does what it reports (got {n})"));
    tap(&mut s, "#name", 0.9, 0.5);
    expect2!(field(&mut s, "#name", |k, _, _| k.visual_focus()), "a tap in the box gives the field focus");
    // name is a held instance: its own function, through its handle
    field(&mut s, "#name", |k, cx, c| k.fn_clear(cx, c, &mut NoUp));
    s.frames(2);
    let t = field(&mut s, "#name", |k, cx, c| k.text(cx, c));
    expect2!(t.is_empty(), format!("clear() empties it (got '{t}')"));
    let t = field(&mut s, "#secret", |k, cx, c| k.text(cx, c));
    expect2!(t == "hunter2", format!("a second field keeps its own text (got '{t}')"));
    // An enum passed through a component: the editor is told what it stands for, whenever
    // the screen changes it.
    let d = field(&mut s, "#secret", |k, cx, c| k.display_text(cx, c));
    expect2!(d == "hunter2", format!("a field shows its text as it is (got '{d}')"));
    s.call_with(|k, cx, c| k.set_hidden(cx, c, true));
    s.frames(2);
    let d = field(&mut s, "#secret", |k, cx, c| k.display_text(cx, c));
    expect2!(d != "hunter2" && !d.is_empty(), format!("echoMode given a value hides it (got '{d}')"));
    let t = field(&mut s, "#secret", |k, cx, c| k.text(cx, c));
    expect2!(t == "hunter2", "...without changing the text itself");
    s.call_with(|k, cx, c| k.set_hidden(cx, c, false));
    s.frames(2);
    let d = field(&mut s, "#secret", |k, cx, c| k.display_text(cx, c));
    expect2!(d == "hunter2", format!("and back again (got '{d}')"));
    // A TextArea is the same on a TextEdit.
    area(&mut s, "#notes", |k, cx, c| k.set_text(cx, c, "one
two".into()));
    s.frames(2);
    let lines = area(&mut s, "#notes", |k, cx, c| k.line_count(cx, c));
    expect2!(lines == 2, format!("a TextArea counts its lines (got {lines})"));
    let h = area(&mut s, "#notes", |k, cx, c| k.content_height(cx, c));
    expect2!(h > 0.0, "...and measures its content");
});

rdil_test!(Text, combo, {
    let mut s = screen();
    s.frames(4);
    expect2!(s.prop("#sizes", "currentText") == "Small", "a ComboBox shows its first row");
    expect2!(s.prop("#sizes", "opened") == "false", "and starts closed");
    tap(&mut s, "#sizes", 0.5, 0.5);
    expect2!(s.prop("#sizes", "opened") == "true", "a tap opens its list");
    // The list is drawn by the overlay, in the screen's own coordinates, under the box.
    let bx = s.find("#sizes").item();
    let boxr = s.rect("#sizes");
    let r = bx.map_or(Rect::default(), |b| rdil_ui::popup::popup_of(s.cx(), b).frame());
    expect2!(r.h > 0.0, "the list has a rectangle of its own");
    expect2!(r.y >= boxr.y + boxr.h, "which is under the box");
    expect2!(r.x >= REGION.x && r.x + r.w <= REGION.x + REGION.w, "and inside the screen");
    // Picking the second row.
    let row_h = num(&mut s, "#sizes", "rowHeight") as f32;
    s.tap_at(r.x + r.w * 0.5, r.y + 4.0 + row_h * 1.5);
    let t = s.prop("#sizes", "currentText");
    expect2!(t == "Medium", format!("tapping a row picks it (got '{t}')"));
    expect2!(s.prop("#sizes", "opened") == "false", "...and closes the list");
    expect2!(s.picks() == 1, "and says activated");
    expect2!(s.picked_text() == "Medium", format!("activated reads the row just picked (got '{}')", s.picked_text()));
    // A box whose currentIndex is bound: activated still reads the pick, and the handler's
    // write to what it is bound to keeps it there.
    expect2!(s.prop("#boundSizes", "currentText") == "Large", "a bound ComboBox starts at its binding");
    tap(&mut s, "#boundSizes", 0.5, 0.5);
    expect2!(s.prop("#boundSizes", "opened") == "true", "the bound box opens");
    let bound = s.find("#boundSizes").item();
    let rb = bound.map_or(Rect::default(), |b| rdil_ui::popup::popup_of(s.cx(), b).frame());
    let row_h = num(&mut s, "#boundSizes", "rowHeight") as f32;
    s.tap_at(rb.x + rb.w * 0.5, rb.y + 4.0 + row_h * 0.5);
    s.frames(2);
    expect2!(s.bound_picked_text() == "Small", format!("activated reads the pick through a binding (got '{}')", s.bound_picked_text()));
    expect2!(s.prop("#boundSizes", "currentText") == "Small", "and the binding brings it back to the pick");
    // Opening again and pressing elsewhere closes it without picking.
    tap(&mut s, "#sizes", 0.5, 0.5);
    expect2!(s.prop("#sizes", "opened") == "true", "it opens again");
    s.tap_at(REGION.x + 8.0, REGION.y + REGION.h - 8.0);
    expect2!(s.prop("#sizes", "opened") == "false", "a press anywhere else closes it");
    expect2!(s.prop("#sizes", "currentText") == "Medium", "and picks nothing");
    expect2!(s.picks() == 1, "nor says activated");
});

rdil_test!(Text, delegates, {
    let mut s = screen();
    s.frames(4);
    tap(&mut s, "#row", 0.5, 0.5);
    expect2!(s.row_clicks() == 1, "an ItemDelegate clicks");
    tap(&mut s, "#checkRow", 0.5, 0.5);
    expect2!(s.prop("#checkRow", "checked") == "true", "a CheckDelegate checks");
    expect2!(s.row_checks() == 1, "and says toggled");
    tap(&mut s, "#checkRow", 0.5, 0.5);
    expect2!(s.prop("#checkRow", "checked") == "false", "and unchecks");
    // A SwipeDelegate follows a drag and settles open past a third.
    drag(&mut s, "#swipeA", 0.8, 0.2, 1);
    s.frames(20);
    let a = num(&mut s, "#swipeA", "swipe_position");
    expect2!(a < -0.9, format!("a swipe left opens the row ({a})"));
    expect2!(s.opens() == 1, "and says opened");
    // Opening another closes the first: only one row is open at a time.
    drag(&mut s, "#swipeB", 0.8, 0.2, 1);
    s.frames(20);
    let (a, b) = (num(&mut s, "#swipeA", "swipe_position"), num(&mut s, "#swipeB", "swipe_position"));
    expect2!(b < -0.9, format!("the second row opens ({b})"));
    expect2!(a > -0.1, format!("...and the first closes ({a})"));
    // A tap on a row that is open closes it rather than clicking it; then a short, slow
    // drag springs back.
    tap(&mut s, "#swipeB", 0.5, 0.5);
    s.frames(20);
    let b = num(&mut s, "#swipeB", "swipe_position");
    expect2!(b > -0.1, format!("a tap on an open row closes it ({b})"));
    drag(&mut s, "#swipeB", 0.5, 0.45, 15);
    s.frames(20);
    let b = num(&mut s, "#swipeB", "swipe_position");
    expect2!(b > -0.1, format!("a short swipe springs back ({b})"));
});

rdil_test_main!();
