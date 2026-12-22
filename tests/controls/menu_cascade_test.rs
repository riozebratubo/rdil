//! Cascading submenus (the Menu.cascade, 2026-11-28; DIL's
//! tests/controls-core/menu_cascade_probe_dtest.cpp), against
//! screens/menu-cascade-probe.dil. A cascading submenu opens beside its row with its menu
//! staying up; a pick closes both, Escape and Left only the submenu; the resting pointer
//! opens and closes submenus after the menu delay, but not once it went into the submenu; a
//! press on the submenu's own row leaves it up; it flips left at the right edge; with
//! cascade off the submenu takes its menu's place; openBeside() cascades a row's own menu.

use rdil_test::screen::{Screen, ScreenOptions};
use rdil_test::{compare, rdil_test, rdil_test_main, verify, verify2};
use rdil_test_controls::style::menu_cascade_probe::MenuCascadeProbe;
use rdil_test_controls::style::theme::Theme;
use rdil_ui::Rect;
use rdil_ui::generated::NoUp;
use rdil_ui::keys::{Key_Down, Key_Escape, Key_Left, Key_Return, Key_Right};

type S = Screen<MenuCascadeProbe>;

fn screen(setup: impl FnOnce(&mut S)) -> Option<S> {
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../../from-dil");   // DIL's fonts, copied
    let face = rdil_render::font::load_file(&format!("{root}/dil/fonts/roboto-flex/RobotoFlex-Regular.ttf"));
    if !face.is_some() {
        return None;
    }
    rdil_render::font::set_default(face, 16.0);
    let mut s: S = Screen::with(ScreenOptions { width: 900.0, height: 700.0, scale: 1.0, ..Default::default() });
    setup(&mut s);
    Some(s)
}

fn frame_of(s: &mut S, sel: &str) -> Rect {
    let it = s.find(sel).item();
    it.map_or(Rect::default(), |i| rdil_ui::popup::popup_of(s.cx(), i).frame())
}

fn show(what: &str, r: Rect) {
    println!("{what}: {:.0},{:.0} {:.0}x{:.0}", r.x, r.y, r.w, r.h);
}

fn opened(s: &mut S, sel: &str) -> bool {
    s.prop(sel, "opened") == "true"
}

fn current(s: &mut S, sel: &str) -> i64 {
    s.prop(sel, "currentIndex").parse().unwrap_or(-99)
}

/// The middle of row `i` of an open menu, in dp (scale 1): its frame, the style's top
/// padding and row height.
fn row_at(s: &mut S, sel: &str, i: i32) -> (f32, f32) {
    let r = frame_of(s, sel);
    let h = Theme::menu_item_height(s.cx()) as f32;
    let pad = Theme::menu_padding(s.cx()) as f32;
    (r.x + r.w * 0.5, r.y + pad + h * (i as f32 + 0.5))
}

fn open_menu(s: &mut S) {
    s.call_with(|k, cx, c| k.fn_open_menu(cx, c, &mut NoUp));
}

/// Opened with the keyboard on "More" (Down, Down), then Right.
fn open_sub_by_keys(s: &mut S) {
    open_menu(s);
    s.frames(3);
    s.key(Key_Down, 0, "");
    s.key(Key_Down, 0, "");
    s.key(Key_Right, 0, "");
    s.frames(5);
}

/// Long enough for the menu delay (Theme.menuShowDelay) to run out.
fn rest(s: &mut S) {
    let ms = Theme::menu_show_delay(s.cx()) as u32 + 250;
    s.advance(ms);
}

fn any_open(s: &mut S) -> bool {
    rdil_ui::popup::any_open(s.cx())
}

macro_rules! screen_or_fail {
    ($setup:expr) => {
        match screen($setup) {
            Some(s) => s,
            None => {
                verify2!(false, "the bundled RobotoFlex face");
                return;
            }
        }
    };
}

rdil_test!(MenuCascade, keyboard_opens_beside_and_escape_goes_back, {
    let mut s = screen_or_fail!(|_| {});
    s.frames(2);
    open_sub_by_keys(&mut s);
    let (m, u) = (frame_of(&mut s, "#menu"), frame_of(&mut s, "#sub"));
    show("menu", m);
    show("submenu", u);
    verify!(opened(&mut s, "#menu"));
    verify!(opened(&mut s, "#sub"));
    // Beside the menu, after its right edge (less the style's overlap), its top within the
    // menu's height.
    verify!(u.x >= m.x + m.w - 8.0);
    verify!(u.y >= m.y - 1.0 && u.y < m.y + m.h);
    // Its first row highlighted (opened from the keyboard).
    compare!(current(&mut s, "#sub"), 0);
    s.key(Key_Escape, 0, "");
    s.frames(5);
    verify!(!opened(&mut s, "#sub"));
    verify!(opened(&mut s, "#menu"));
    // The keyboard is the menu's again, on the row it was on.
    compare!(current(&mut s, "#menu"), 1);
    s.key(Key_Down, 0, "");
    s.frames(2);
    compare!(current(&mut s, "#menu"), 2);
    s.key(Key_Escape, 0, "");
    s.frames(5);
    verify!(!opened(&mut s, "#menu"));
});

rdil_test!(MenuCascade, pick_in_submenu_closes_both, {
    let mut s = screen_or_fail!(|_| {});
    s.frames(2);
    open_sub_by_keys(&mut s);
    verify!(opened(&mut s, "#sub"));
    s.key(Key_Return, 0, "");
    s.frames(5);
    compare!(s.inner_picked(), 1);
    verify!(!opened(&mut s, "#sub"));
    verify!(!opened(&mut s, "#menu"));
    verify!(!any_open(&mut s));
});

rdil_test!(MenuCascade, left_closes_only_the_submenu, {
    let mut s = screen_or_fail!(|_| {});
    s.frames(2);
    open_sub_by_keys(&mut s);
    verify!(opened(&mut s, "#sub"));
    s.key(Key_Left, 0, "");
    s.frames(5);
    verify!(!opened(&mut s, "#sub"));
    verify!(opened(&mut s, "#menu"));
    compare!(current(&mut s, "#menu"), 1);
    // Right again: open, first row.
    s.key(Key_Right, 0, "");
    s.frames(5);
    verify!(opened(&mut s, "#sub"));
    compare!(current(&mut s, "#sub"), 0);
    s.key(Key_Escape, 0, "");
    s.key(Key_Escape, 0, "");
    s.frames(5);
    verify!(!any_open(&mut s));
});

rdil_test!(MenuCascade, hover_opens_and_another_row_closes, {
    let mut s = screen_or_fail!(|_| {});
    s.frames(2);
    open_menu(&mut s);
    s.frames(3);
    let (x, y) = row_at(&mut s, "#menu", 1);
    s.hover(x, y);
    s.frames(2);
    verify!(!opened(&mut s, "#sub")); // not before the delay
    rest(&mut s);
    let o = opened(&mut s, "#sub");
    println!("after resting on More: submenu open {o}");
    verify!(o);
    verify!(opened(&mut s, "#menu"));
    // Hovered, not keyed: no row of the submenu highlighted.
    compare!(current(&mut s, "#sub"), -1);
    let (x, y) = row_at(&mut s, "#menu", 2);
    s.hover(x, y);
    s.frames(2);
    verify!(opened(&mut s, "#sub")); // still, until the delay
    rest(&mut s);
    let o = opened(&mut s, "#sub");
    println!("after resting on Plain: submenu open {o}");
    verify!(!o);
    verify!(opened(&mut s, "#menu"));
});

rdil_test!(MenuCascade, pointer_gone_into_submenu_keeps_it, {
    let mut s = screen_or_fail!(|_| {});
    s.frames(2);
    open_menu(&mut s);
    s.frames(3);
    let (x, y) = row_at(&mut s, "#menu", 1);
    s.hover(x, y);
    rest(&mut s);
    verify!(opened(&mut s, "#sub"));
    // Across another row of the menu and on into the submenu, faster than the delay.
    let (x, y) = row_at(&mut s, "#menu", 2);
    s.hover(x, y);
    s.frames(1);
    let (x, y) = row_at(&mut s, "#sub", 0);
    s.hover(x, y);
    rest(&mut s);
    let o = opened(&mut s, "#sub");
    println!("after crossing Plain into the submenu: submenu open {o}");
    verify!(o);
    verify!(opened(&mut s, "#menu"));
});

rdil_test!(MenuCascade, press_on_its_row_keeps_it_up, {
    let mut s = screen_or_fail!(|_| {});
    s.frames(2);
    open_sub_by_keys(&mut s);
    verify!(opened(&mut s, "#sub"));
    let (x, y) = row_at(&mut s, "#menu", 1);
    s.tap_at(x, y);
    s.frames(5);
    let (os, om) = (opened(&mut s, "#sub"), opened(&mut s, "#menu"));
    println!("after a tap on More: submenu open {os}, menu open {om}");
    verify!(os);
    verify!(om);
    // A tap on another row of the menu picks it: everything closes.
    let (x, y) = row_at(&mut s, "#menu", 0);
    s.tap_at(x, y);
    s.frames(5);
    compare!(s.first_picked(), 1);
    verify!(!any_open(&mut s));
});

rdil_test!(MenuCascade, tap_in_submenu_picks_and_closes_both, {
    let mut s = screen_or_fail!(|_| {});
    s.frames(2);
    open_sub_by_keys(&mut s);
    let (x, y) = row_at(&mut s, "#sub", 0);
    s.tap_at(x, y);
    s.frames(5);
    compare!(s.inner_picked(), 1);
    verify!(!any_open(&mut s));
});

rdil_test!(MenuCascade, flips_left_at_the_right_edge, {
    let mut s = screen_or_fail!(|_| {});
    s.frames(2);
    s.call_with(|k, cx, c| k.fn_open_menu_at(cx, c, &mut NoUp, 880.0));
    s.frames(3);
    s.key(Key_Down, 0, "");
    s.key(Key_Down, 0, "");
    s.key(Key_Right, 0, "");
    s.frames(5);
    let (m, u) = (frame_of(&mut s, "#menu"), frame_of(&mut s, "#sub"));
    show("menu at the edge", m);
    show("submenu", u);
    verify!(opened(&mut s, "#sub"));
    verify!(u.x + u.w <= m.x + 8.0);
    verify!(u.x >= 0.0);
});

rdil_test!(MenuCascade, cascade_off_takes_the_menus_place, {
    let mut s = screen_or_fail!(|s: &mut S| s.between(|k, cx, c| k.set_cascade_on(cx, c, false)));
    s.frames(2);
    open_sub_by_keys(&mut s);
    let (om, os) = (opened(&mut s, "#menu"), opened(&mut s, "#sub"));
    println!("cascade off: menu open {om}, submenu open {os}");
    verify!(!om);
    verify!(os);
    // Left: the menu back, on its row.
    s.key(Key_Left, 0, "");
    s.frames(5);
    verify!(!opened(&mut s, "#sub"));
    verify!(opened(&mut s, "#menu"));
    compare!(current(&mut s, "#menu"), 1);
    s.key(Key_Escape, 0, "");
    s.frames(5);
    verify!(!any_open(&mut s));
});

rdil_test!(MenuCascade, open_beside_a_rows_own_menu, {
    let mut s = screen_or_fail!(|_| {});
    s.frames(2);
    open_menu(&mut s);
    s.frames(3);
    s.call_with(|k, cx, c| k.fn_open_ctx(cx, c, &mut NoUp));
    s.frames(5);
    let (m, u) = (frame_of(&mut s, "#menu"), frame_of(&mut s, "#ctx"));
    show("menu", m);
    show("row's menu", u);
    verify!(opened(&mut s, "#menu"));
    verify!(opened(&mut s, "#ctx"));
    verify!(u.x >= m.x + m.w - 8.0);
    let (x, y) = row_at(&mut s, "#ctx", 0);
    s.tap_at(x, y);
    s.frames(5);
    compare!(s.ctx_picked(), 1);
    verify!(!any_open(&mut s));
});

rdil_test_main!();
