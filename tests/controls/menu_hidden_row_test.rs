//! A Menu row hidden between two openings: the menu must be as tall as the rows it shows
//! (DIL's tests/controls-core/menu_hidden_row_probe_dtest.cpp), against
//! screens/menu-hidden-row-probe.dil. an app's window menu kept the room of its "Force
//! close" row once that row was switched off (2026-11-27).

use rdil_test::screen::{Screen, ScreenOptions};
use rdil_test::{compare, rdil_test, rdil_test_main, verify2};
use rdil_test_controls::style::menu_hidden_row_probe::MenuHiddenRowProbe;
use rdil_ui::generated::NoUp;

type S = Screen<MenuHiddenRowProbe>;

/// The bundled RobotoFlex as the default face, as DIL's driver sets it.
fn screen() -> Option<S> {
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../../from-dil");   // DIL's fonts, copied
    let face = rdil_render::font::load_file(&format!("{root}/dil/fonts/roboto-flex/RobotoFlex-Regular.ttf"));
    if !face.is_some() {
        return None;
    }
    rdil_render::font::set_default(face, 16.0);
    Some(Screen::with(ScreenOptions { width: 800.0, height: 800.0, scale: 1.0, ..Default::default() }))
}

/// The open menu's height, as `frames` frames after the opening have it.
fn open_height(s: &mut S, shown: bool, what: &str, frames: usize) -> f32 {
    s.call_with(|k, cx, c| if shown { k.fn_open_shown(cx, c, &mut NoUp) } else { k.fn_open_hidden(cx, c, &mut NoUp) });
    // (call_with runs five frames after the call, as DIL's s.call() does)
    s.frames(frames);
    let fr = rdil_ui::popup::top_frame(s.cx());
    let menu = s.menu();
    let content = rdil_ui::popup::popup_of(s.cx(), menu).content;
    let ch = content.map_or(-1.0, |c| s.cx().tree.frame(c).h);
    println!("{what} (last row {}, {frames} frames): popup {:.1}x{:.1}, content {ch:.1} high", if shown { "shown" } else { "hidden" }, fr.w, fr.h);
    s.key(rdil_ui::keys::Key_Escape, 0, "");
    s.frames(10);
    fr.h
}

rdil_test!(MenuHiddenRow, hidden_after_shown, {
    let Some(mut s) = screen() else {
        verify2!(false, "the bundled RobotoFlex face");
        return;
    };
    s.frames(3);
    let with = open_height(&mut s, true, "first", 10);
    let without = open_height(&mut s, false, "second", 10);
    let again = open_height(&mut s, true, "third", 10);
    println!("with {with:.1}, without {without:.1}, with again {again:.1}");
    compare!(without < with - 1.0, true);
    compare!(again > without + 1.0, true);
});

rdil_test!(MenuHiddenRow, hidden_from_the_start, {
    let Some(mut s) = screen() else {
        verify2!(false, "the bundled RobotoFlex face");
        return;
    };
    s.frames(3);
    let without = open_height(&mut s, false, "first", 10);
    let with = open_height(&mut s, true, "second", 10);
    println!("without {without:.1}, with {with:.1}");
    compare!(without < with - 1.0, true);
});

// The first frame after the opening already the right size (an app's menu is a window
// of its own, sized as it opens).
rdil_test!(MenuHiddenRow, right_at_the_first_frame, {
    let Some(mut s) = screen() else {
        verify2!(false, "the bundled RobotoFlex face");
        return;
    };
    s.frames(3);
    let with = open_height(&mut s, true, "first", 1);
    let without = open_height(&mut s, false, "second", 1);
    println!("with {with:.1}, without {without:.1} (one frame each)");
    compare!(without < with - 1.0, true);
});

/// The open menu's ScrollView: the Flickable under the popup's content.
fn menu_scroll(s: &mut S) -> Option<rdil_ui::ItemId> {
    let menu = s.menu();
    let mut todo: Vec<rdil_ui::ItemId> = rdil_ui::popup::popup_of(s.cx(), menu).content.into_iter().collect();
    while let Some(id) = todo.pop() {
        let t = &s.cx().tree;
        if t.flickable(id).is_some_and(|f| f.scroll.is_some()) {
            return Some(id);
        }
        if let Some(n) = t.get(id) {
            todo.extend_from_slice(n.kids());
        }
    }
    None
}

/// A finger dragged down through the open menu's first row: the most the rows were
/// pulled away from their place while it was down (|contentY|, px).
fn pulled(s: &mut S, sv: rdil_ui::ItemId, dy: f32) -> f32 {
    let (x, y) = (150.0, 115.0);
    let mut most = 0.0f32;
    s.press(1, x, y);
    for i in 1..=12 {
        s.pointer_move(1, x, y + dy * i as f32 / 12.0);
        most = most.max(s.cx().tree.flickable(sv).map_or(0.0, |f| f.content_y().abs()));
    }
    s.release(1, x, y + dy);
    s.frames(30);
    most
}

// 2026-12-14: a menu whose rows all fit took a swipe all the same and was pulled about
// inside its card (its ScrollView took every drag on its axis); written
// Flickable.AutoFlickIfNeeded, it scrolls only when the room cut it short.
rdil_test!(MenuHiddenRow, swiped_only_when_cut_short, {
    let Some(mut s) = screen() else {
        verify2!(false, "the bundled RobotoFlex face");
        return;
    };
    s.frames(3);
    s.call_with(|k, cx, c| k.fn_open_shown(cx, c, &mut NoUp));
    s.frames(10);
    let Some(sv) = menu_scroll(&mut s) else {
        verify2!(false, "the menu's ScrollView");
        return;
    };
    let fits = s.cx().tree.flickable(sv).is_some_and(|f| !f.can_flick_v());
    let moved = pulled(&mut s, sv, 60.0);
    println!("all rows fit: can flick {}, pulled {moved:.1}px", !fits);
    compare!(fits, true);
    compare!(moved < 0.5, true);
});

rdil_test!(MenuHiddenRow, cut_short_still_scrolls, {
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../../from-dil");   // DIL's fonts, copied
    let face = rdil_render::font::load_file(&format!("{root}/dil/fonts/roboto-flex/RobotoFlex-Regular.ttf"));
    if !face.is_some() {
        verify2!(false, "the bundled RobotoFlex face");
        return;
    }
    rdil_render::font::set_default(face, 16.0);
    // A window too short for the three rows: the popup cuts the menu to it.
    let mut s: S = Screen::with(ScreenOptions { width: 800.0, height: 110.0, scale: 1.0, ..Default::default() });
    s.frames(3);
    s.call_with(|k, cx, c| k.fn_open_shown(cx, c, &mut NoUp));
    s.frames(10);
    let Some(sv) = menu_scroll(&mut s) else {
        verify2!(false, "the menu's ScrollView");
        return;
    };
    let fr = rdil_ui::popup::top_frame(s.cx());
    let (can, max) = s.cx().tree.flickable(sv).map_or((false, 0.0), |f| (f.can_flick_v(), f.max_y()));
    println!("cut short: popup {:.1}x{:.1} at y {:.1}, can flick {can}, max {max:.1}", fr.w, fr.h, fr.y);
    compare!(can, true);
    compare!(max > 0.5, true);
    // The wheel never leaves the bounds, so a finger dragged up from the top shows it
    // moves: contentY goes past 0 towards the end.
    let (x, y) = (fr.x + fr.w * 0.5, fr.y + fr.h - 5.0);
    s.press(1, x, y);
    for i in 1..=12 {
        s.pointer_move(1, x, y - 60.0 * i as f32 / 12.0);
    }
    let at = s.cx().tree.flickable(sv).map_or(0.0, |f| f.content_y());
    s.release(1, x, y - 60.0);
    s.frames(30);
    println!("cut short: dragged up, contentY {at:.1}");
    compare!(at > 0.5, true);
});

rdil_test_main!();
