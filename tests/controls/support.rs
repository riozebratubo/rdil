//! What the ported controls-core drivers share: DIL's frame-by-frame set-up (scale 1, so a
//! dp is a px; 16 ms frames; 400 dp wide and tall enough for a column of controls), and the
//! tree walks their C++ did with `kid()`, `text_in()` and `typed_in()`.
#![allow(dead_code)]

use rdil_test::screen::{Screen, ScreenOptions};
use rdil_ui::generated::Component;
use rdil_ui::{Cx, ItemId, Rect};

/// DIL's drivers: `dil::begin_region({0, 0, 400, h}, 1.0)`, `dt` 0.016.
pub fn screen<T: Component>(height: f32) -> Screen<T> {
    rdil_test_controls::install_font();
    Screen::with(ScreenOptions { width: 400.0, height, scale: 1.0, dt: 0.016, start: 0.0 })
}

/// The `i`-th child of `it`, as DIL's child_list() has them.
pub fn kid(cx: &Cx, it: Option<ItemId>, i: usize) -> Option<ItemId> {
    cx.tree.child_at(it?, i)
}

/// A chain of `kid()`s.
pub fn kids(cx: &Cx, it: Option<ItemId>, path: &[usize]) -> Option<ItemId> {
    path.iter().try_fold(it?, |at, &i| cx.tree.child_at(at, i))
}

pub fn frame_of(cx: &Cx, it: Option<ItemId>) -> Rect {
    it.map_or(Rect::default(), |i| cx.tree.frame(i))
}

/// The first Text at or under `it`.
pub fn text_in(cx: &Cx, it: Option<ItemId>) -> Option<ItemId> {
    let it = it?;
    if cx.tree.text(it).is_some() {
        return Some(it);
    }
    let mut i = 0;
    while let Some(k) = cx.tree.child_at(it, i) {
        if let Some(t) = text_in(cx, Some(k)) {
            return Some(t);
        }
        i += 1;
    }
    None
}

/// What the first Text at or under `it` says ("(none)" for none).
pub fn text_of(cx: &Cx, it: Option<ItemId>) -> String {
    text_in(cx, it).and_then(|t| cx.tree.text(t)).map_or_else(|| "(none)".to_string(), |t| t.text.clone())
}

/// What a SpinBox shows: the text of the field it types in, a TextInput, not a Text.
pub fn typed_in(cx: &Cx, it: Option<ItemId>) -> String {
    let Some(it) = it else { return "(none)".to_string() };
    if let Some(t) = cx.tree.text_input(it) {
        return t.text().to_string();
    }
    let mut i = 0;
    while let Some(k) = cx.tree.child_at(it, i) {
        let s = typed_in(cx, Some(k));
        if s != "(none)" {
            return s;
        }
        i += 1;
    }
    "(none)".to_string()
}

/// DIL's `at()`: down or up at a point, then two frames (Screen's press and release run
/// the first themselves).
pub fn at<T: Component>(s: &mut Screen<T>, x: f32, y: f32, down: bool) {
    if down {
        s.press(1, x, y);
    } else {
        s.release(1, x, y);
    }
    s.frames(1);
}

/// DIL's `tap()`: down and up at a fraction of the item's frame.
pub fn tap_item<T: Component>(s: &mut Screen<T>, it: Option<ItemId>, fx: f32, fy: f32) {
    let r = frame_of(s.cx(), it);
    at(s, r.x + r.w * fx, r.y + r.h * fy, true);
    at(s, r.x + r.w * fx, r.y + r.h * fy, false);
}

/// DIL's `drag()`: down at one fraction of the width, along to another, up there.
pub fn drag_item<T: Component>(s: &mut Screen<T>, it: Option<ItemId>, fx0: f32, fx1: f32) {
    let r = frame_of(s.cx(), it);
    let y = r.y + r.h * 0.5;
    s.press(1, r.x + r.w * fx0, y);
    s.frames(1);
    s.pointer_move(1, r.x + r.w * fx1, y);
    s.frames(1);
    s.release(1, r.x + r.w * fx1, y);
    s.frames(1);
}

/// A property read through reflection, as a number.
pub fn num<T: Component>(s: &mut Screen<T>, selector: &str, name: &str) -> f64 {
    let v = s.prop(selector, name);
    v.parse().unwrap_or_else(|_| panic!("{selector} {name}: '{v}' is not a number"))
}

pub fn flag<T: Component>(s: &mut Screen<T>, selector: &str, name: &str) -> bool {
    s.prop(selector, name) == "true"
}

/// The item a selector names.
pub fn item<T: Component>(s: &mut Screen<T>, selector: &str) -> Option<ItemId> {
    s.find(selector).item()
}

/// What a held control answers through its own type -- an alias of an editor, a function
/// of its own -- inside a frame of its own (DIL's `s->name().text()`). The default when
/// nothing matches or the control is not a `C`.
pub fn control<T: Component, C: 'static, R: Default>(s: &mut Screen<T>, selector: &str, f: impl FnOnce(&mut C, &mut Cx, &rdil_ui::Ctx) -> R) -> R {
    let it = s.find(selector).item();
    let mut out = R::default();
    s.call_with(|_, cx, c| {
        if let Some(comp) = it.and_then(|i| cx.tree.component_of(i))
            && let Some(Some(v)) = comp.with(cx, |k, cx| k.as_any_mut().downcast_mut::<C>().map(|k| f(k, cx, c)))
        {
            out = v;
        }
    });
    out
}
