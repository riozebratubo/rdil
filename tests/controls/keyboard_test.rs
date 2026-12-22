//! The soft keyboard and the fields above it (DIL's
//! tests/controls-core/keyboard_dtest.cpp), against screens/keyboard-test.dil. The host is
//! played here: what Android's bridge does when the keyboard comes up is tell Screen how
//! tall it is and lay the screen out in the room left -- a smaller region (rdil-test's
//! Screen::set_region, which DIL's Screen<T> could not do; its driver kept raw frames).
//! Scale 1, so a dp is a px and the drag threshold is 8 px.

#[path = "support.rs"]
mod support;

use rdil_test::screen::{Screen, ScreenOptions};
use rdil_test::{expect2, rdil_test, rdil_test_main};
use rdil_test_controls::style::keyboard_test::KeyboardTest;
use rdil_test_controls::style::text_field::TextField;
use rdil_ui::input::{InputKind, LEFT_BUTTON, PointerDevice};
use rdil_ui::{ItemId, Rect, screen};
use support::control;

type S = Screen<KeyboardTest>;
const W: f32 = 400.0;
const H: f32 = 800.0;

fn screen_() -> S {
    rdil_test_controls::install_font();
    let mut s: S = Screen::with(ScreenOptions { width: W, height: H, scale: 1.0, dt: 1.0 / 60.0, start: 0.0 });
    screen::set_size(s.cx(), W, H);
    s
}

/// The keyboard comes up, or goes: the host's two jobs, then a frame.
fn keyboard(s: &mut S, dp: f32) {
    screen::set_keyboard(s.cx(), dp);
    s.set_region(W, H - dp);
    s.frame();
}

/// DIL's press (+2 frames), move (+1), release (+3), with a touch or a mouse.
fn press(s: &mut S, x: f32, y: f32, dev: PointerDevice) {
    s.input(InputKind::Press, 1, x, y, dev, LEFT_BUTTON);
    s.frames(2);
}
fn move_to(s: &mut S, x: f32, y: f32) {
    s.input(InputKind::Move, 1, x, y, PointerDevice::Touch, LEFT_BUTTON);
    s.frames(1);
}
fn release(s: &mut S, x: f32, y: f32, dev: PointerDevice) {
    s.input(InputKind::Release, 1, x, y, dev, LEFT_BUTTON);
    s.frames(3);
}
fn tap(s: &mut S, (x, y): (f32, f32)) {
    press(s, x, y, PointerDevice::Touch);
    release(s, x, y, PointerDevice::Touch);
}

fn at(r: Rect, fx: f32, fy: f32) -> (f32, f32) {
    (r.x + r.w * fx, r.y + r.h * fy)
}

fn inside(inner: Rect, outer: Rect) -> bool {
    inner.y >= outer.y - 0.5 && inner.y + inner.h <= outer.y + outer.h + 0.5
}

/// A finger down on `from`, dragged `up` px, then lifted.
fn drag_up(s: &mut S, from: (f32, f32), up: f32) {
    press(s, from.0, from.1, PointerDevice::Touch);
    for i in 1..=8 {
        move_to(s, from.0, from.1 - up * i as f32 / 8.0);
    }
    release(s, from.0, from.1 - up, PointerDevice::Touch);
}

fn focused(s: &mut S, sel: &str) -> bool {
    control(s, sel, |k: &mut TextField, _, _| k.visual_focus())
}

fn page(s: &mut S) -> ItemId {
    s.page()
}
fn offset(s: &mut S) -> f32 {
    let p = page(s);
    s.cx().tree.flickable(p).map_or(0.0, |f| f.offset())
}
fn max_offset(s: &mut S) -> f32 {
    let p = page(s);
    s.cx().tree.flickable(p).map_or(0.0, |f| f.max_offset())
}
fn viewport(s: &mut S) -> Rect {
    let p = page(s);
    s.cx().tree.flickable(p).map_or(Rect::default(), |f| f.viewport())
}
fn set_offset(s: &mut S, px: f32) {
    let p = page(s);
    s.cx().tree.set_content_y(p, px);
}

fn near(got: f32, want: f32, tol: f32) -> bool {
    (got - want).abs() <= tol
}

rdil_test!(Keyboard, room, {
    let mut s = screen_();
    s.frames(3);
    expect2!(near(s.kb_height() as f32, 0.0, 0.01), "no keyboard: keyboardHeight is 0");
    expect2!(near(s.room() as f32, H, 0.01), format!("and the whole height is visible ({})", s.room()));
    keyboard(&mut s, 300.0);
    s.frames(2);
    expect2!(near(s.kb_height() as f32, 300.0, 0.01), "keyboardHeight is what the host said");
    expect2!(near(s.room() as f32, H - 300.0, 0.01), format!("visibleHeight is what is above it ({})", s.room()));
    // The bar under the page follows the room there is.
    let f = s.rect("#foot");
    expect2!(near(f.y + f.h, H - 300.0, 0.5), format!("the footer rides up with the keyboard ({})", f.y + f.h));
    keyboard(&mut s, 0.0);
    s.frames(2);
    expect2!(near(s.room() as f32, H, 0.01), "the keyboard goes: the whole height again");
    let f = s.rect("#foot");
    expect2!(near(f.y + f.h, H, 0.5), "and the footer is back at the bottom");
    // A bar taller than the keyboard (the navigation bar it sits over) wins.
    screen::set_insets(s.cx(), 0.0, 0.0, 0.0, 48.0);
    keyboard(&mut s, 20.0);
    s.frames(2);
    expect2!(near(s.room() as f32, H - 48.0, 0.01), format!("the larger of the bar and the keyboard is taken off ({})", s.room()));
    screen::set_insets(s.cx(), 0.0, 0.0, 0.0, 0.0);
    keyboard(&mut s, 0.0);
});

rdil_test!(Keyboard, drag_vs_tap, {
    let mut s = screen_();
    s.frames(5);
    let bx = s.rect("#top");
    // Dragging the page from a field is scrolling: the keyboard must not come up under a
    // finger that only meant to move the list.
    drag_up(&mut s, at(bx, 0.5, 0.5), 120.0);
    let o = offset(&mut s);
    expect2!(o > 60.0, format!("a finger dragged from a field scrolls the page (offset {o})"));
    expect2!(!focused(&mut s, "#top"), "and does not give the field focus");
    set_offset(&mut s, 0.0);
    s.frames(3);
    // A tap does, anywhere in the box.
    let box2 = s.rect("#top");
    tap(&mut s, at(box2, 0.5, 0.5));
    expect2!(focused(&mut s, "#top"), "a tap on a field gives it focus");
    let foot = s.rect("#foot");
    tap(&mut s, at(foot, 0.5, 0.5));
    expect2!(focused(&mut s, "#foot") && !focused(&mut s, "#top"), "a tap on another moves it");
    tap(&mut s, at(box2, 0.02, 0.5));
    expect2!(focused(&mut s, "#top"), "a tap in the padding at the edge of the box does too");
    // A mouse acts on the press: a click that begins a selection has to have the focus.
    tap(&mut s, at(foot, 0.5, 0.5));
    let (x, y) = at(box2, 0.5, 0.5);
    press(&mut s, x, y, PointerDevice::Mouse);
    expect2!(focused(&mut s, "#top"), "a mouse press focuses the field before the button is up");
    release(&mut s, x, y, PointerDevice::Mouse);
    // activeFocusOnPress: false keeps a press from focusing it.
    let m = max_offset(&mut s);
    set_offset(&mut s, m);
    s.frames(3);
    let shy = s.rect("#shy");
    tap(&mut s, at(shy, 0.02, 0.5));
    expect2!(!focused(&mut s, "#shy"), "activeFocusOnPress: false -- a tap at its edge does not focus it");
    tap(&mut s, at(shy, 0.5, 0.5));
    expect2!(!focused(&mut s, "#shy"), "nor does a tap in its middle");
});

rdil_test!(Keyboard, scrolls_the_typed_field_into_view, {
    let mut s = screen_();
    s.frames(5);
    // Far enough down that `low` sits at the bottom of the page as it is.
    let m = max_offset(&mut s);
    set_offset(&mut s, m);
    s.frames(3);
    let vp0 = viewport(&mut s);
    {
        let f = s.rect("#low");
        let dy = f.y + f.h - (vp0.y + vp0.h) + 24.0;
        let o = offset(&mut s);
        set_offset(&mut s, o + dy);
        s.frames(3);
    }
    let low0 = s.rect("#low");
    expect2!(inside(low0, vp0), "the field is on the page to begin with");
    tap(&mut s, at(low0, 0.5, 0.5));
    expect2!(focused(&mut s, "#low"), "and is tapped");
    let before = offset(&mut s);
    keyboard(&mut s, 300.0);
    s.frames(40);
    let vp1 = viewport(&mut s);
    let low1 = s.rect("#low");
    expect2!(vp1.h < vp0.h - 250.0, format!("the page has less room: {} of {}", vp1.h, vp0.h));
    expect2!(low0.y + low0.h - vp0.y > vp1.h, "which the field, where it was, would be under");
    expect2!(inside(low1, vp1), format!("but the page has scrolled to show it (field {}..{} in {}..{})", low1.y, low1.y + low1.h, vp1.y, vp1.y + vp1.h));
    let o = offset(&mut s);
    expect2!(o != before || low1.y + low1.h <= vp1.y + vp1.h, "by scrolling, not by luck");
    // It stays there: not scrolled around again once it has been shown.
    s.frames(60);
    let o2 = offset(&mut s);
    expect2!(near(o2, o, 0.5), format!("and stays where it is put ({o2} vs {o})"));
    // The keyboard goes; the field is still on the page.
    keyboard(&mut s, 0.0);
    s.frames(40);
    let (low2, vp2) = (s.rect("#low"), viewport(&mut s));
    expect2!(inside(low2, vp2), "with the keyboard away it is still in view");
});

rdil_test!(Keyboard, untouched_editor_stays_put, {
    let mut s = screen_();
    s.frames(5);
    // Half way down whatever this style's page is long enough for.
    let mid = max_offset(&mut s) * 0.5;
    expect2!(mid > 40.0, "the page is long enough to stand half way down");
    set_offset(&mut s, mid);
    s.frames(3);
    keyboard(&mut s, 300.0);
    s.frames(40);
    let o = offset(&mut s);
    expect2!(near(o, mid, 0.5), format!("no focus: the keyboard does not move the page ({o} vs {mid})"));
    keyboard(&mut s, 0.0);
    s.frames(4);
    // The footer field is not in the page, so focusing it moves nothing in it.
    let f = s.rect("#foot");
    tap(&mut s, at(f, 0.5, 0.5));
    expect2!(focused(&mut s, "#foot"), "the footer field takes a tap");
    keyboard(&mut s, 300.0);
    s.frames(40);
    let o = offset(&mut s);
    expect2!(near(o, mid, 0.5), format!("a field outside the page leaves the page alone ({o} vs {mid})"));
    let f2 = s.rect("#foot");
    expect2!(near(f2.y + f2.h, H - 300.0, 0.5), "and is above the keyboard");
    keyboard(&mut s, 0.0);
});

rdil_test_main!();
