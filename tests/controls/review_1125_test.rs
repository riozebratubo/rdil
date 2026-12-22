//! Controls review 2026-11-25, pass 43 (DIL's tests/controls-core/review_1125_probe_dtest.cpp),
//! against screens/review-1125-probe.dil: sideways drags kept by the controls on a
//! SwipeView's page, vertical controls in a scrolling page, the wheel over a sideways
//! SwipeView, a TextArea's mouse drag, right to left (TimePicker, editable ComboBox, a long
//! list), and a dialog's arrows in the language's direction.

use rdil_test::screen::{Screen, ScreenOptions};
use rdil_test::{compare, compare_near, rdil_test, rdil_test_main, verify, verify2};
use rdil_test_controls::style::review_1125_probe::{Review1125Dialog, Review1125Page, Review1125Rtl, Review1125Swipe};
use rdil_ui::generated::NoUp;
use rdil_ui::input::{InputKind, LEFT_BUTTON, PointerDevice};
use rdil_ui::keys::{Key_Down, Key_Left, Key_Right, Key_Tab, Key_Up};
use rdil_ui::{Component, Cx, ItemId};

fn screen<T: Component>(w: f32, h: f32) -> Screen<T> {
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../../from-dil");   // DIL's fonts, copied
    let face = rdil_render::font::load_file(&format!("{root}/dil/fonts/roboto-flex/RobotoFlex-Regular.ttf"));
    if face.is_some() {
        rdil_render::font::set_default(face, 16.0);
    }
    Screen::with(ScreenOptions { width: w, height: h, scale: 1.0, dt: 1.0 / 60.0, start: 0.0 })
}

/// DIL's press / move / release with a device: the event, then the frame that routes it.
fn ev<T: Component>(s: &mut Screen<T>, kind: InputKind, d: PointerDevice, x: f32, y: f32) {
    let id = if d == PointerDevice::Mouse { 0 } else { 1 };
    s.input(kind, id, x, y, d, LEFT_BUTTON);
    s.frame();
}

/// A press at (x, y), moved by (dx, dy) in ten steps a frame apart, held still (no fling)
/// and let go.
fn drag<T: Component>(s: &mut Screen<T>, d: PointerDevice, x: f32, y: f32, dx: f32, dy: f32) {
    ev(s, InputKind::Press, d, x, y);
    s.advance(30);
    for i in 1..=10 {
        ev(s, InputKind::Move, d, x + dx * i as f32 / 10.0, y + dy * i as f32 / 10.0);
        s.advance(16);
    }
    s.advance(300);
    ev(s, InputKind::Release, d, x + dx, y + dy);
    s.advance(1500);
}

/// The language for one test, and the one before it back afterwards.
struct Language(String);
impl Language {
    fn set(code: &str) -> Language {
        let was = rdil_text::i18n::current_language();
        rdil_text::i18n::set_language(code);
        Language(was)
    }
}
impl Drop for Language {
    fn drop(&mut self) {
        rdil_text::i18n::set_language(&self.0);
    }
}

rdil_test!(Ctl1125Swipe, controls_keep_sideways_drag, {
    let ids = ["sl", "rs", "sw", "dl", "sd"];
    let fx = [0.8, 0.8, 0.1, 0.5, 0.7];
    for dev in 0..2 {
        for k in 0..5 {
            let d = if dev == 1 { PointerDevice::Mouse } else { PointerDevice::Touch };
            let mut s = screen::<Review1125Swipe>(400.0, 700.0);
            s.frames(5);
            let r = s.rect(&format!("#{}", ids[k]));
            let (x, y) = (r.x + r.w * fx[k], r.y + r.h * 0.5);
            // Left far enough for every one: the SwipeDelegate's row past half way.
            drag(&mut s, d, x, y, if k == 4 { -200.0 } else { -150.0 }, 0.0);
            let what = format!("{} {}", if dev == 1 { "mouse" } else { "finger" }, ids[k]);
            compare!(s.page(), 0);
            match k {
                0 => verify2!(s.sl_v() < 0.5, format!("{what}: slider at {}", s.sl_v())),
                1 => verify2!(s.rs_v() < 0.6, format!("{what}: second handle at {}", s.rs_v())),
                2 => verify2!(!s.sw_on(), format!("{what}: switch still on")),
                3 => verify2!((s.dl_v() - 0.5).abs() > 0.05, format!("{what}: dial at {}", s.dl_v())),
                _ => verify2!(s.sd_pos() < -0.5, format!("{what}: row at {}", s.sd_pos())),
            }
        }
    }
});

rdil_test!(Ctl1125Page, vertical_controls_keep_their_drag, {
    for dev in 0..2 {
        let d = if dev == 1 { PointerDevice::Mouse } else { PointerDevice::Touch };
        let n = if dev == 1 { "mouse" } else { "finger" };
        {
            let mut s = screen::<Review1125Page>(400.0, 900.0);
            s.frames(5);
            let r = s.rect("#vs");
            drag(&mut s, d, r.x + r.w * 0.5, r.y + r.h * 0.5, 0.0, -80.0);
            verify2!(s.cy() < 1.0, format!("{n}: the page moved {} under a vertical slider", s.cy()));
            verify2!(s.vs_v() > 0.6, format!("{n}: vertical slider at {}", s.vs_v()));
        }
        {
            let mut s = screen::<Review1125Page>(400.0, 900.0);
            s.frames(5);
            let r = s.rect("#dv");
            drag(&mut s, d, r.x + r.w * 0.8, r.y + r.h * 0.5, 0.0, -50.0);
            verify2!(s.cy() < 1.0, format!("{n}: the page moved {} under a dial", s.cy()));
            verify2!((s.dv_v() - 0.5).abs() > 0.05, format!("{n}: dial at {}", s.dv_v()));
        }
    }
    // Across a horizontal slider, up and down is still the page's.
    let mut s = screen::<Review1125Page>(400.0, 900.0);
    s.frames(5);
    let r = s.rect("#hs");
    drag(&mut s, PointerDevice::Touch, r.x + r.w * 0.5, r.y + r.h * 0.5, 0.0, -120.0);
    verify2!(s.cy() > 60.0, format!("a finger up a horizontal slider moved the page {}", s.cy()));
    compare_near!(s.hs_v(), 0.5, 0.001);
});

rdil_test!(Ctl1125Page, wheel_over_sideways_swipe_view_scrolls_page, {
    let mut s = screen::<Review1125Page>(400.0, 900.0);
    s.frames(5);
    let r = s.rect("#inner");
    s.hover(r.x + r.w * 0.5, r.y + r.h * 0.5);
    s.advance(300);
    for _ in 0..2 {
        s.wheel(r.x + r.w * 0.5, r.y + r.h * 0.5, 0.0, -1.0);
        s.advance(30);
    }
    s.advance(1500);
    verify2!(s.cy() > 20.0, format!("the wheel over the SwipeView moved the page {}", s.cy()));
    compare!(s.in_page(), 0);
});

rdil_test!(Ctl1125Page, text_area_mouse_below_the_text_selects, {
    {
        let mut s = screen::<Review1125Page>(400.0, 900.0);
        s.frames(5);
        let r = s.rect("#ta");
        // Below the one line, dragged up onto it and along.
        drag(&mut s, PointerDevice::Mouse, r.x + r.w * 0.8, r.y + r.h * 0.8, -150.0, -130.0);
        verify2!(s.cy() < 1.0, format!("a mouse drag in the TextArea moved the page {}", s.cy()));
        verify2!(s.ta_focus(), "the TextArea has no focus");
        verify2!(!s.ta_sel().is_empty(), "the drag selected nothing");
    }
    // A finger from the same place still scrolls the page.
    let mut s = screen::<Review1125Page>(400.0, 900.0);
    s.frames(5);
    let r = s.rect("#ta");
    drag(&mut s, PointerDevice::Touch, r.x + r.w * 0.8, r.y + r.h * 0.8, 0.0, -130.0);
    verify2!(s.cy() > 60.0, format!("a finger in the TextArea moved the page {}", s.cy()));
    verify2!(!s.ta_focus(), "a finger scrolling the page focused the TextArea");
});

rdil_test!(Ctl1125Rtl, time_picker_hour_first, {
    let mut s = screen::<Review1125Rtl>(600.0, 700.0);
    s.frames(5);
    let (hour, min) = (s.rect("text:'07'"), s.rect("text:'00'"));
    verify2!(hour.x + hour.w <= min.x, format!("the hour at x {}, the minute at {}", hour.x, min.x));
});

fn first_editor(cx: &Cx, it: Option<ItemId>) -> Option<ItemId> {
    let it = it?;
    if cx.tree.text_input(it).is_some() {
        return Some(it);
    }
    (0..).map_while(|i| cx.tree.child_at(it, i)).find_map(|k| first_editor(cx, Some(k)))
}

rdil_test!(Ctl1125Rtl, editable_combo_text_at_the_start, {
    let mut s = screen::<Review1125Rtl>(600.0, 700.0);
    s.frames(5);
    let ce = s.find("#ce").item();
    let cx = s.cx();
    let t = first_editor(cx, ce);
    verify!(t.is_some());
    let Some(t) = t else { return };
    let at = cx.tree.text_input(t).map(|e| e.position_to_rectangle(0)).unwrap_or_default();
    let w = cx.tree.frame(t).w;
    // Right to left the text runs from the right-hand end: its first letter starts past
    // the middle of the field.
    verify2!(at.x > w * 0.5, format!("the text starts at {} of {w}", at.x));
});

fn flick_under(cx: &Cx, it: Option<ItemId>) -> Option<ItemId> {
    let it = it?;
    if cx.tree.flickable(it).is_some() {
        return Some(it);
    }
    (0..).map_while(|i| cx.tree.child_at(it, i)).find_map(|k| flick_under(cx, Some(k)))
}

/// How far the open list is scrolled, px (-1: no list): reached through the box's Popup.
fn list_offset(s: &mut Screen<Review1125Rtl>, combo: Option<ItemId>) -> f32 {
    let Some(c) = combo else { return -1.0 };
    let content = rdil_ui::popup::popup_of(s.cx(), c).content;
    let cx = s.cx();
    flick_under(cx, content).and_then(|f| cx.tree.flickable(f)).map_or(-1.0, |f| f.content_y())
}

rdil_test!(Ctl1125Rtl, combo_list_back_to_the_top, {
    let mut s = screen::<Review1125Rtl>(600.0, 700.0);
    s.frames(5);
    // Opened with a click, as a desktop's: the open list has the arrows then.
    let cl = s.find("#cl").item();
    let r = s.rect("#cl");
    ev(&mut s, InputKind::Press, PointerDevice::Mouse, r.x + r.w * 0.5, r.y + r.h * 0.5);
    ev(&mut s, InputKind::Release, PointerDevice::Mouse, r.x + r.w * 0.5, r.y + r.h * 0.5);
    s.advance(600);
    compare_near!(list_offset(&mut s, cl), 0.0, 0.01);
    for _ in 0..15 {
        s.key(Key_Down, 0, "");
        s.frames(2);
    }
    s.advance(300);
    let o = list_offset(&mut s, cl);
    verify2!(o > 20.0, format!("the list did not scroll to its end: {o}"));
    for _ in 0..15 {
        s.key(Key_Up, 0, "");
        s.frames(2);
    }
    s.advance(600);
    // Back at the top, its padding showing again.
    compare_near!(list_offset(&mut s, cl), 0.0, 0.01);
});

rdil_test!(Ctl1125Dialog, right_key_goes_right, {
    for rtl in [false, true] {
        let _l = Language::set(if rtl { "ar" } else { "" });
        let mut s = screen::<Review1125Dialog>(800.0, 600.0);
        s.frames(5);
        s.call_with(|k, cx, c| k.fn_open_dialog(cx, c, &mut NoUp));
        s.advance(600);
        s.key(Key_Tab, 0, "");
        s.frames(3);
        // The dialog's own tree, which holds the keyboard while it is up.
        let top = rdil_ui::popup::overlay::key_root(s.cx());
        verify!(top.is_some());
        let Some(top) = top else { continue };
        let a = s.cx().tree.active_focus_item(top);
        verify!(a.is_some());
        let Some(a) = a else { continue };
        let from = s.cx().tree.frame(a).x;
        s.key(Key_Right, 0, "");
        s.frames(3);
        let b = s.cx().tree.active_focus_item(top);
        verify!(b.is_some() && b != Some(a));
        let Some(b) = b else { continue };
        // To the button on the right, or round to the left-hand end from the right-most.
        let cx = s.cx();
        let mut most = cx.tree.frame(a).x;
        if let Some(row) = cx.tree.get(a).and_then(|n| n.parent) {
            for k in (0..).map_while(|i| cx.tree.child_at(row, i)) {
                if cx.tree.effective_visible(k) {
                    most = most.max(cx.tree.frame(k).x);
                }
            }
        }
        let last = cx.tree.frame(a).x >= most;
        let bx = cx.tree.frame(b).x;
        verify2!(if last { bx < from } else { bx > from }, format!("{}: Right went from x {from} to {bx}{}", if rtl { "right to left" } else { "left to right" }, if last { " (from the right-most)" } else { "" }));
        s.key(Key_Left, 0, "");
        s.frames(3);
        verify2!(s.cx().tree.active_focus_item(top) == Some(a), "Left did not come back");
    }
});

rdil_test_main!();
