//! Controls review 2026-11-23f (DIL's tests/controls-core/review_1123f_probe_dtest.cpp):
//! controls at a large text size, with a real face so text measures, against
//! screens/review-1123f-probe.dil. Every shown Text inside each control sits inside it,
//! fits its own box and is not elided, at 100%, at 200% and after a change while the screen
//! is up; the same for an open Menu, Dialog and ComboBox list; a Menu grows to its rows.

use rdil_test::screen::{Screen, ScreenOptions};
use rdil_test::{compare, rdil_test, rdil_test_main, verify2};
use rdil_test_controls::style::review_1123f_probe::Review1123fScale;
use rdil_ui::generated::NoUp;
use rdil_ui::keys::Key_Escape;
use rdil_ui::{Cx, ItemId, Rect, screen};

type S = Screen<Review1123fScale>;

/// The bundled RobotoFlex as the default face, and the app's text size before the screen
/// is built.
fn make(scale: f32) -> Option<S> {
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../../from-dil");   // DIL's fonts, copied
    let face = rdil_render::font::load_file(&format!("{root}/dil/fonts/roboto-flex/RobotoFlex-Regular.ttf"));
    if !face.is_some() {
        return None;
    }
    rdil_render::font::set_default(face, 16.0);
    Some(Screen::with_setup(ScreenOptions { width: 1400.0, height: 1400.0, scale: 1.0, ..Default::default() }, |cx| screen::set_app_font_scale(cx, scale)))
}

/// Every shown Text under `it`: inside `bx`, as tall as its lines, not elided.
fn check_texts(cx: &Cx, it: Option<ItemId>, bx: Rect, name: &str) -> i32 {
    let Some(it) = it else { return 0 };
    if !cx.tree.effective_visible(it) {
        return 0;
    }
    let mut bad = 0;
    if let Some(t) = cx.tree.text(it)
        && !t.text.is_empty()
    {
        let f = cx.tree.frame(it);
        let inside = f.x >= bx.x - 1.0 && f.y >= bx.y - 1.0 && f.x + f.w <= bx.x + bx.w + 1.0 && f.y + f.h <= bx.y + bx.h + 1.0;
        let tall = t.content_height() <= f.h + 1.0;
        let whole = !t.truncated();
        if !inside || !tall || !whole {
            println!("  {name}: Text '{}' {:.1},{:.1} {:.1}x{:.1} content_h {:.1} elided {}, box {:.1},{:.1} {:.1}x{:.1}", t.text, f.x, f.y, f.w, f.h, t.content_height(), t.truncated(), bx.x, bx.y, bx.w, bx.h);
            bad += 1;
        }
    }
    let mut i = 0;
    while let Some(k) = cx.tree.child_at(it, i) {
        bad += check_texts(cx, Some(k), bx, name);
        i += 1;
    }
    bad
}

const IDS: [&str; 23] = ["bt", "cb", "rb", "sw", "tbn", "rbn", "dbn", "idl", "cdl", "sdl", "lb", "co", "sp", "tf", "ta", "tb", "gb", "tlb", "mb", "tu", "fr", "pn", "dtb"];

fn check_all(s: &mut S) -> i32 {
    let mut bad = 0;
    for id in IDS {
        let it = s.find(&format!("#{id}")).item();
        let cx = s.cx();
        let f = it.map_or(Rect::default(), |i| cx.tree.frame(i));
        bad += check_texts(cx, it, f, id);
    }
    bad
}

fn check_popup(s: &mut S, owner: ItemId, name: &str, frame: Option<&mut Rect>) -> i32 {
    let content = rdil_ui::popup::popup_of(s.cx(), owner).content;
    if content.is_none() {
        println!("{name}: no content");
        return 1;
    }
    let fr = rdil_ui::popup::top_frame(s.cx());
    if let Some(f) = frame {
        *f = fr;
    }
    println!("{name}: {:.1},{:.1} {:.1}x{:.1}", fr.x, fr.y, fr.w, fr.h);
    check_texts(s.cx(), content, fr, name)
}

rdil_test!(Ctl1123f, texts_fit_at_scale_1, {
    let Some(mut s) = make(1.0) else {
        verify2!(false, "the bundled RobotoFlex face");
        return;
    };
    s.frames(3);
    compare!(check_all(&mut s), 0);
});

rdil_test!(Ctl1123f, texts_fit_at_scale_2, {
    let Some(mut s) = make(2.0) else { return };
    s.frames(3);
    compare!(check_all(&mut s), 0);
});

rdil_test!(Ctl1123f, texts_follow_a_scale_change, {
    let Some(mut s) = make(1.0) else { return };
    s.frames(3);
    screen::set_app_font_scale(s.cx(), 2.0);
    s.frames(3);
    compare!(check_all(&mut s), 0);
});

rdil_test!(Ctl1123f, popups_fit_at_scale_2, {
    let Some(mut s) = make(2.0) else { return };
    s.frames(3);
    let mut bad = 0;
    s.call_with(|k, cx, c| k.fn_open_menu(cx, c, &mut NoUp));
    s.frames(10);
    let menu = s.menu();
    bad += check_popup(&mut s, menu, "menu", None);
    s.key(Key_Escape, 0, "");
    s.frames(10);
    s.call_with(|k, cx, c| k.fn_open_dialog(cx, c, &mut NoUp));
    s.frames(20);
    let dlg = s.dlg();
    bad += check_popup(&mut s, dlg, "dialog", None);
    s.key(Key_Escape, 0, "");
    s.frames(20);
    s.call_with(|k, cx, c| k.fn_open_combo(cx, c, &mut NoUp));
    s.frames(10);
    let co = s.co();
    bad += check_popup(&mut s, co, "combo", None);
    compare!(bad, 0);
});

rdil_test!(Ctl1123f, open_menu_follows_a_scale_change, {
    let Some(mut s) = make(1.0) else { return };
    s.frames(3);
    s.call_with(|k, cx, c| k.fn_open_menu(cx, c, &mut NoUp));
    s.frames(10);
    screen::set_app_font_scale(s.cx(), 2.0);
    s.frames(10);
    let menu = s.menu();
    compare!(check_popup(&mut s, menu, "menu", None), 0);
});

// A Menu is at least menuWidth and grows to its widest row, but material2's
// (menuFixedWidth) is exactly menuWidth and elides, as the own Material Menu does.
rdil_test!(Ctl1123f, menus_grow_to_long_rows, {
    let Some(mut s) = make(1.0) else { return };
    s.frames(3);
    let mut r = Rect::default();
    s.call_with(|k, cx, c| k.fn_open_menu(cx, c, &mut NoUp));
    s.frames(10);
    let menu = s.menu();
    check_popup(&mut s, menu, "short", Some(&mut r));
    compare!(r.w >= s.menu_width() as f32 - 0.5, true);
    s.key(Key_Escape, 0, "");
    s.frames(10);
    if s.menu_fixed() {
        println!("this style's menus are menuWidth exactly, long rows elided");
        return;
    }
    let mut bad = 0;
    s.call_with(|k, cx, c| k.fn_open_menu_long(cx, c, &mut NoUp));
    s.frames(10);
    let m = s.menu_long();
    bad += check_popup(&mut s, m, "plain", None);
    s.key(Key_Escape, 0, "");
    s.frames(10);
    s.call_with(|k, cx, c| k.fn_open_menu_long_c(cx, c, &mut NoUp));
    s.frames(10);
    let m = s.menu_long_c();
    bad += check_popup(&mut s, m, "checkable", None);
    compare!(bad, 0);
});

rdil_test_main!();
